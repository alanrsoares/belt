//! `belt update` — self-upgrade for the dispatcher and its sibling tools.
//!
//! Upgrades every belt binary it can find, picking the mechanism from how
//! belt was installed:
//!
//! * **Homebrew** — `brew update`, then `brew upgrade` for the tap formulas
//!   whose binaries are present.
//! * **cargo** — `cargo install --git <repo> <crate>` for each installed tool.
//! * **anything else** — download the newest release asset from GitHub and
//!   swap the binary in place, verifying the `.sha256` sidecar when the
//!   release carries one (best effort, like `install.sh`).
//!
//! `belt update --check` compares installed versions against the newest
//! releases and changes nothing; it exits 1 when an update is available.
//!
//! GitHub is reached over `curl`/`wget` (the workspace is std-only, so there
//! is no HTTP client of our own). `BELT_API_URL` overrides the release
//! endpoint for tests and mirrors, exactly like `install.sh`.

use std::cmp::Ordering;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

use local_common::json::{parse, JsonValue};

use crate::TOOLS;

/// The GitHub repo releases and formulas live in.
const REPO: &str = "alanrsoares/belt";
/// The Homebrew tap that carries the belt formulas.
const TAP: &str = "alanrsoares/tap";
/// Where `cargo install` pulls the sources from.
const GIT_URL: &str = "https://github.com/alanrsoares/belt";

/// How belt got onto this machine, which decides how it upgrades.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Brew,
    Cargo,
    Standalone,
}

/// `belt update [--check]` — upgrade every installed belt binary.
pub fn run(args: &[String]) -> ExitCode {
    let mut check = false;
    for arg in args {
        match arg.as_str() {
            "--check" => check = true,
            "-h" | "--help" => {
                println!("usage: belt update [--check]\n\nself-upgrade belt and its installed tools; --check reports without changing anything");
                return ExitCode::SUCCESS;
            }
            other => {
                eprintln!(
                    "belt update: unknown argument '{other}'\n\nusage: belt update [--check]"
                );
                return ExitCode::from(2);
            }
        }
    }
    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(err) => {
            eprintln!("belt update: cannot locate the belt binary: {err}");
            return ExitCode::FAILURE;
        }
    };
    let tools = installed_tools();
    if check {
        return check_versions(&tools);
    }
    match detect_method(&exe) {
        Method::Brew => apply_brew(&tools),
        Method::Cargo => apply_cargo(&tools),
        Method::Standalone => apply_standalone(&tools),
    }
}

// --- install detection -------------------------------------------------------

/// Classify an executable path: Homebrew keeps versions under a `Cellar`
/// directory, cargo keeps binaries in `$CARGO_HOME/bin`.
pub fn method_from_path(path: &Path, cargo_bin: Option<&Path>) -> Method {
    if path.components().any(|c| c.as_os_str() == "Cellar") {
        Method::Brew
    } else if cargo_bin.is_some_and(|bin| path.parent() == Some(bin)) {
        Method::Cargo
    } else {
        Method::Standalone
    }
}

fn detect_method(exe: &Path) -> Method {
    let path = exe.canonicalize().unwrap_or_else(|_| exe.to_path_buf());
    let cargo_bin = cargo_home()
        .map(|home| home.join("bin"))
        .and_then(|bin| bin.canonicalize().ok());
    method_from_path(&path, cargo_bin.as_deref())
}

fn cargo_home() -> Option<PathBuf> {
    std::env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cargo")))
}

/// The binary file name for a crate: `belt`, or `belt-<crate>` for tools.
pub fn bin_name(crate_name: &str) -> String {
    if crate_name == "belt" {
        "belt".to_string()
    } else {
        format!("belt-{crate_name}")
    }
}

/// Every belt binary we can see: the dispatcher itself plus every tool whose
/// `belt-<tool>` binary sits next to it or on PATH.
fn installed_tools() -> Vec<(&'static str, PathBuf)> {
    let mut tools = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        tools.push(("belt", exe));
    }
    for tool in TOOLS {
        if let Some(bin) = locate(&bin_name(tool.name)) {
            tools.push((tool.name, bin));
        }
    }
    tools
}

/// Find an installed binary by file name: next to this executable first,
/// then anywhere on PATH.
fn locate(name: &str) -> Option<PathBuf> {
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let sibling = dir.join(&file);
            if sibling.is_file() {
                return Some(sibling);
            }
        }
    }
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(&file))
        .find(|path| path.is_file())
}

// --- versions ----------------------------------------------------------------

/// The `<os>-<arch>` suffix release assets are named with, e.g. `macos-arm64`.
pub fn platform_tag() -> Result<String, String> {
    platform_tag_for(std::env::consts::OS, std::env::consts::ARCH)
}

pub fn platform_tag_for(os: &str, arch: &str) -> Result<String, String> {
    let os = match os {
        "macos" => "macos",
        "linux" => "linux",
        "windows" => "windows",
        other => return Err(format!("unsupported OS: {other}")),
    };
    let arch = match arch {
        "aarch64" | "arm64" => "arm64",
        "x86_64" => "x64",
        other => return Err(format!("unsupported architecture: {other}")),
    };
    Ok(format!("{os}-{arch}"))
}

/// True for a bare `X.Y[.Z...]` numeric version, the shape release tags use.
pub fn is_version(token: &str) -> bool {
    !token.is_empty()
        && token
            .split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
}

/// Compare two dotted versions component-wise, so `0.10.0` sorts above
/// `0.9.9` the way semver intends.
pub fn cmp_semver(a: &str, b: &str) -> Ordering {
    let av: Vec<&str> = a.split('.').collect();
    let bv: Vec<&str> = b.split('.').collect();
    for i in 0..av.len().max(bv.len()) {
        let x = av.get(i).copied().unwrap_or("0");
        let y = bv.get(i).copied().unwrap_or("0");
        match (x.parse::<u64>(), y.parse::<u64>()) {
            (Ok(x), Ok(y)) => match x.cmp(&y) {
                Ordering::Equal => continue,
                order => return order,
            },
            _ => return x.cmp(y),
        }
    }
    Ordering::Equal
}

/// Pull the first version-looking token out of a `--version` banner.
pub fn version_from_output(text: &str) -> Option<String> {
    text.split_whitespace()
        .find(|token| is_version(token))
        .map(str::to_string)
}

fn local_version(bin: &Path) -> Option<String> {
    let out = Command::new(bin).arg("--version").output().ok()?;
    if !out.status.success() {
        return None;
    }
    version_from_output(&String::from_utf8_lossy(&out.stdout))
}

// --- GitHub ------------------------------------------------------------------

/// GitHub token for API rate limits, when the user has one around.
fn token() -> Option<String> {
    std::env::var("GITHUB_TOKEN")
        .or_else(|_| std::env::var("GH_TOKEN"))
        .ok()
        .filter(|t| !t.is_empty())
}

/// GET `url` with curl (preferred) or wget, writing the body to `dest` when
/// given; returns the body text otherwise.
fn http_get(url: &str, dest: Option<&Path>) -> Result<String, String> {
    let token = token();
    for prog in ["curl", "wget"] {
        let mut cmd = Command::new(prog);
        cmd.stderr(Stdio::piped());
        if dest.is_some() {
            cmd.stdout(Stdio::null());
        } else {
            cmd.stdout(Stdio::piped());
        }
        if prog == "curl" {
            cmd.arg("-fsSL");
            if let Some(t) = &token {
                cmd.args(["-H", &format!("Authorization: Bearer {t}")]);
            }
            if let Some(d) = dest {
                cmd.args(["-o"]).arg(d);
            }
            cmd.arg(url);
        } else {
            cmd.arg("-q");
            if let Some(t) = &token {
                cmd.arg(format!("--header=Authorization: Bearer {t}"));
            }
            if let Some(d) = dest {
                cmd.args(["-O"]).arg(d);
            } else {
                cmd.arg("-O-");
            }
            cmd.arg(url);
        }
        match cmd.output() {
            Ok(out) => {
                if out.status.success() {
                    return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
                }
                let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
                let mut msg = format!("{prog} could not fetch {url}");
                if !stderr.is_empty() {
                    msg.push_str(": ");
                    msg.push_str(&stderr);
                }
                if stderr.contains("403") || stderr.contains("rate") {
                    msg.push_str("\nhint: anonymous GitHub API calls are rate limited; retry with GITHUB_TOKEN=$(gh auth token) belt update");
                }
                return Err(msg);
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
            Err(err) => return Err(format!("{prog} failed: {err}")),
        }
    }
    Err("need curl or wget to reach GitHub".to_string())
}

fn fetch_text(url: &str) -> Result<String, String> {
    http_get(url, None)
}

fn fetch_asset(url: &str, dest: &Path) -> Result<(), String> {
    http_get(url, Some(dest)).map(|_| ())
}

/// The newest releases, newest first, from GitHub (or `BELT_API_URL`).
fn fetch_releases() -> Result<Vec<JsonValue>, String> {
    let url = std::env::var("BELT_API_URL")
        .unwrap_or_else(|_| format!("https://api.github.com/repos/{REPO}/releases?per_page=100"));
    let text = fetch_text(&url)?;
    let json = parse(&text).map_err(|err| format!("could not parse the release feed: {err}"))?;
    json.as_array()
        .map(|array| array.to_vec())
        .ok_or_else(|| "unexpected release feed: expected an array".to_string())
}

/// The newest release of one crate, as `(version, release)`.
pub fn latest_for<'a>(
    releases: &'a [JsonValue],
    crate_name: &str,
) -> Option<(&'a str, &'a JsonValue)> {
    let prefix = format!("{crate_name}-v");
    releases.iter().find_map(|release| {
        let tag = release.get("tag_name").and_then(JsonValue::as_str)?;
        let version = tag.strip_prefix(&prefix)?;
        is_version(version).then_some((version, release))
    })
}

/// The download URL of one asset inside a release, by exact name.
pub fn asset_url<'a>(release: &'a JsonValue, name: &str) -> Option<&'a str> {
    release
        .get("assets")?
        .as_array()?
        .iter()
        .find(|asset| asset.get("name").and_then(JsonValue::as_str) == Some(name))
        .and_then(|asset| {
            asset
                .get("browser_download_url")
                .and_then(JsonValue::as_str)
        })
}

// --- standalone swap ---------------------------------------------------------

/// sha256 of a file via `shasum` (macOS) or `sha256sum` (Linux), when either
/// is available; `None` when neither can run.
fn sha256_of(path: &Path) -> Option<String> {
    let run = |prog: &str, flags: &[&str]| Command::new(prog).args(flags).arg(path).output();
    let out = match run("shasum", &["-a", "256"]) {
        Ok(out) => out,
        Err(err) if err.kind() == io::ErrorKind::NotFound => run("sha256sum", &[]).ok()?,
        Err(_) => return None,
    };
    if !out.status.success() {
        return None;
    }
    String::from_utf8_lossy(&out.stdout)
        .split_whitespace()
        .next()
        .map(str::to_string)
}

/// Verify a downloaded asset against its `.sha256` sidecar when both are
/// available; best effort, mirroring `install.sh`.
fn verify(asset: &Path, sidecar: Option<String>) -> Result<(), String> {
    let Some(expected) =
        sidecar.and_then(|text| text.split_whitespace().next().map(str::to_string))
    else {
        return Ok(()); // no sidecar: nothing to verify against
    };
    let Some(actual) = sha256_of(asset) else {
        return Ok(()); // no hasher on this box: skip, like install.sh
    };
    if expected != actual {
        return Err(format!(
            "checksum mismatch for {}: expected {expected}, got {actual}",
            asset.display()
        ));
    }
    Ok(())
}

/// Unpack `archive` into `dir` with tar.
fn untar(archive: &Path, dir: &Path) -> Result<(), String> {
    let status = Command::new("tar")
        .args(["-xzf"])
        .arg(archive)
        .args(["-C"])
        .arg(dir)
        .status()
        .map_err(|err| format!("could not run tar: {err}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("tar failed on {}", archive.display()))
    }
}

fn backup_path(target: &Path) -> PathBuf {
    let name = target
        .file_name()
        .map(|n| format!("{}.old", n.to_string_lossy()))
        .unwrap_or_else(|| "belt.old".to_string());
    target.with_file_name(name)
}

/// Put `fresh` in place of `target`. A plain rename fails when the target is
/// the running executable (Windows locks it), so fall back to moving the old
/// file aside first, then dropping the backup once the new one is in.
fn replace_file(target: &Path, fresh: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(fresh, std::fs::Permissions::from_mode(0o755))?;
    }
    match std::fs::rename(fresh, target) {
        Ok(()) => Ok(()),
        Err(first) => {
            let backup = backup_path(target);
            std::fs::rename(target, &backup)?;
            match std::fs::rename(fresh, target) {
                Ok(()) => {
                    let _ = std::fs::remove_file(&backup);
                    Ok(())
                }
                Err(second) => {
                    let _ = std::fs::rename(&backup, target);
                    Err(io::Error::new(
                        second.kind(),
                        format!("{}: {second}; then: {first}", target.display()),
                    ))
                }
            }
        }
    }
}

/// Clear the Gatekeeper quarantine bit so the new binary can run (best
/// effort; release binaries are signed by the linker but unnotarized).
fn clear_quarantine(path: &Path) {
    if std::env::consts::OS != "macos" {
        return;
    }
    let _ = Command::new("xattr")
        .args(["-d", "com.apple.quarantine"])
        .arg(path)
        .status();
}

fn temp_dir() -> io::Result<PathBuf> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("belt-update-{}-{nanos:x}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// Download the newest release of each tool and swap the binaries in place.
fn apply_standalone(tools: &[(&'static str, PathBuf)]) -> ExitCode {
    let platform = match platform_tag() {
        Ok(platform) => platform,
        Err(err) => {
            eprintln!("belt update: {err}");
            return ExitCode::FAILURE;
        }
    };
    let releases = match fetch_releases() {
        Ok(releases) => releases,
        Err(err) => {
            eprintln!("belt update: {err}");
            return ExitCode::FAILURE;
        }
    };
    let work = match temp_dir() {
        Ok(work) => work,
        Err(err) => {
            eprintln!("belt update: could not create a work dir: {err}");
            return ExitCode::FAILURE;
        }
    };
    let mut failures = 0;
    for (crate_name, bin) in tools {
        match update_one(crate_name, bin, &platform, &releases, &work) {
            Ok(()) => {}
            Err(err) => {
                eprintln!("belt update: {crate_name}: {err}");
                failures += 1;
            }
        }
    }
    let _ = std::fs::remove_dir_all(&work);
    if failures > 0 {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

/// Bring one tool up to the newest release, or explain why it stays put.
fn update_one(
    crate_name: &str,
    bin: &Path,
    platform: &str,
    releases: &[JsonValue],
    work: &Path,
) -> Result<(), String> {
    let Some((latest, release)) = latest_for(releases, crate_name) else {
        println!("- {crate_name}: no release found, skipped");
        return Ok(());
    };
    let local = local_version(bin);
    if let Some(l) = &local {
        match cmp_semver(l, latest) {
            Ordering::Equal => {
                println!("- {crate_name}: up to date ({l})");
                return Ok(());
            }
            Ordering::Greater => {
                println!("- {crate_name}: {l} is newer than {latest}, skipped");
                return Ok(());
            }
            Ordering::Less => {}
        }
    }
    let asset = format!("{}-{}.tar.gz", bin_name(crate_name), platform);
    let Some(url) = asset_url(release, &asset) else {
        println!("- {crate_name}: no {platform} release yet, skipped");
        return Ok(());
    };
    println!(
        "» {crate_name}: {} → {latest}",
        local.as_deref().unwrap_or("?")
    );
    let archive = work.join(&asset);
    fetch_asset(url, &archive)?;
    // Best-effort sidecar: a missing or unfetchable checksum file only means
    // we cannot verify, not that the download is wrong.
    let sidecar =
        asset_url(release, &format!("{asset}.sha256")).and_then(|url| fetch_text(url).ok());
    verify(&archive, sidecar)?;
    untar(&archive, work)?;
    let fresh = work.join(format!(
        "{}{}",
        bin_name(crate_name),
        std::env::consts::EXE_SUFFIX
    ));
    replace_file(bin, &fresh)
        .map_err(|err| format!("could not replace {}: {err}", bin.display()))?;
    clear_quarantine(bin);
    println!("✓ {} updated to {latest}", bin.display());
    Ok(())
}

// --- brew & cargo ------------------------------------------------------------

fn run_brew(args: &[&str]) -> Result<(), String> {
    let status = Command::new("brew").args(args).status().map_err(|err| {
        if err.kind() == io::ErrorKind::NotFound {
            "installed via Homebrew but `brew` is not on PATH".to_string()
        } else {
            format!("could not run brew: {err}")
        }
    })?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("brew {} exited with {status}", args.join(" ")))
    }
}

/// Let Homebrew do the upgrade: refresh the tap, then upgrade every formula
/// whose binary is installed.
fn apply_brew(tools: &[(&'static str, PathBuf)]) -> ExitCode {
    let formulas: Vec<String> = tools
        .iter()
        .map(|(crate_name, _)| format!("{TAP}/{}", bin_name(crate_name)))
        .collect();
    if let Err(err) = run_brew(&["update"]) {
        eprintln!("belt update: {err}");
        return ExitCode::FAILURE;
    }
    let mut upgrade = vec!["upgrade".to_string()];
    upgrade.extend(formulas);
    let refs: Vec<&str> = upgrade.iter().map(String::as_str).collect();
    if let Err(err) = run_brew(&refs) {
        eprintln!("belt update: {err}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

/// Rebuild each crate from the repo with cargo; cargo replaces the binaries
/// in its bin dir itself.
fn apply_cargo(tools: &[(&'static str, PathBuf)]) -> ExitCode {
    for (crate_name, _) in tools {
        println!("» cargo install --git {GIT_URL} {crate_name}");
        let status = Command::new("cargo")
            .args(["install", "--git", GIT_URL, crate_name])
            .status();
        match status {
            Ok(status) if status.success() => {}
            Ok(status) => {
                eprintln!("belt update: cargo install {crate_name} exited with {status}");
                return ExitCode::FAILURE;
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                eprintln!("belt update: installed via cargo but `cargo` is not on PATH");
                return ExitCode::FAILURE;
            }
            Err(err) => {
                eprintln!("belt update: could not run cargo: {err}");
                return ExitCode::FAILURE;
            }
        }
    }
    ExitCode::SUCCESS
}

// --- check mode ---------------------------------------------------------------

/// Report what would change without changing anything. Exits 1 when an
/// update is available, so scripts can gate on it.
fn check_versions(tools: &[(&'static str, PathBuf)]) -> ExitCode {
    let releases = match fetch_releases() {
        Ok(releases) => releases,
        Err(err) => {
            eprintln!("belt update: {err}");
            return ExitCode::FAILURE;
        }
    };
    let mut outdated = 0;
    for (crate_name, bin) in tools {
        let local = local_version(bin);
        let latest = latest_for(&releases, crate_name).map(|(version, _)| version.to_string());
        match (local, latest) {
            (Some(l), Some(la)) if cmp_semver(&l, &la) == Ordering::Equal => {
                println!("{crate_name} {l} — up to date");
            }
            (local, Some(la)) => {
                outdated += 1;
                println!(
                    "{crate_name} {} → {la} — update available",
                    local.as_deref().unwrap_or("?")
                );
            }
            (Some(l), None) => println!("{crate_name} {l} — no release found"),
            (None, None) => println!("{crate_name} — version unknown, no release found"),
        }
    }
    if outdated > 0 {
        println!("\n{outdated} update(s) available — run `belt update`");
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_numerically() {
        assert_eq!(cmp_semver("0.5.0", "0.5.0"), Ordering::Equal);
        assert_eq!(cmp_semver("0.10.0", "0.9.9"), Ordering::Greater);
        assert_eq!(cmp_semver("1.2", "1.2.0"), Ordering::Equal);
        assert_eq!(cmp_semver("0.5.1", "0.6.0"), Ordering::Less);
        assert!(is_version("0.5.1"));
        assert!(is_version("1.2.3.4"));
        assert!(!is_version("belt-jwt"));
        assert!(!is_version(""));
        assert!(!is_version("0.5.x"));
    }

    #[test]
    fn version_banner_yields_the_version_token() {
        assert_eq!(
            version_from_output("belt 0.5.0\n").as_deref(),
            Some("0.5.0")
        );
        assert_eq!(
            version_from_output("belt-jwt 0.5.1").as_deref(),
            Some("0.5.1")
        );
        assert_eq!(version_from_output("0.7.0").as_deref(), Some("0.7.0"));
        assert_eq!(version_from_output("belt: something else"), None);
    }

    #[test]
    fn platform_tags_match_release_assets() {
        assert_eq!(platform_tag_for("macos", "aarch64").unwrap(), "macos-arm64");
        assert_eq!(platform_tag_for("macos", "x86_64").unwrap(), "macos-x64");
        assert_eq!(platform_tag_for("linux", "x86_64").unwrap(), "linux-x64");
        assert_eq!(
            platform_tag_for("windows", "x86_64").unwrap(),
            "windows-x64"
        );
        assert!(platform_tag_for("plan9", "x86_64").is_err());
        assert!(platform_tag_for("linux", "riscv64").is_err());
    }

    #[test]
    fn install_method_reads_off_the_path() {
        let cellar = Path::new("/opt/homebrew/Cellar/belt/0.5.0/bin/belt");
        assert_eq!(method_from_path(cellar, None), Method::Brew);
        let linuxbrew = Path::new("/home/alan/.linuxbrew/Cellar/belt-jwt/0.5.1/bin/belt-jwt");
        assert_eq!(method_from_path(linuxbrew, None), Method::Brew);
        let cargo = Path::new("/home/alan/.cargo/bin/belt");
        assert_eq!(
            method_from_path(cargo, Some(Path::new("/home/alan/.cargo/bin"))),
            Method::Cargo
        );
        assert_eq!(
            method_from_path(Path::new("/home/alan/.local/bin/belt"), None),
            Method::Standalone
        );
    }

    #[test]
    fn bin_names_match_formula_and_asset_shape() {
        assert_eq!(bin_name("belt"), "belt");
        assert_eq!(bin_name("jwt"), "belt-jwt");
        assert_eq!(bin_name("webdriver"), "belt-webdriver");
    }

    const RELEASES: &str = r#"[
        {"tag_name":"webdriver-v0.8.0","assets":[]},
        {"tag_name":"belt-v0.5.0","assets":[]},
        {"tag_name":"v0.3.0","assets":[]},
        {"tag_name":"jwt-v0.5.1","assets":[]}
    ]"#;

    #[test]
    fn latest_release_picks_the_newest_per_crate() {
        let releases: Vec<JsonValue> = parse(RELEASES)
            .unwrap()
            .as_array()
            .map(|array| array.to_vec())
            .unwrap();
        assert_eq!(latest_for(&releases, "belt").map(|(v, _)| v), Some("0.5.0"));
        assert_eq!(latest_for(&releases, "jwt").map(|(v, _)| v), Some("0.5.1"));
        assert_eq!(
            latest_for(&releases, "webdriver").map(|(v, _)| v),
            Some("0.8.0")
        );
        // The old all-in-one bundle tags must not match any crate, and a
        // crate with no release must not match anything.
        assert_eq!(latest_for(&releases, "local-common"), None);
        assert_eq!(latest_for(&releases, "portkill"), None);
    }

    #[test]
    fn assets_are_found_by_exact_name() {
        let release = parse(
            r#"{"tag_name":"belt-v0.5.0","assets":[
                {"name":"belt-macos-arm64.tar.gz","browser_download_url":"https://x/belt-macos-arm64.tar.gz"},
                {"name":"belt-macos-arm64.tar.gz.sha256","browser_download_url":"https://x/belt-macos-arm64.tar.gz.sha256"}
            ]}"#,
        )
        .unwrap();
        assert_eq!(
            asset_url(&release, "belt-macos-arm64.tar.gz"),
            Some("https://x/belt-macos-arm64.tar.gz")
        );
        assert_eq!(
            asset_url(&release, "belt-macos-arm64.tar.gz.sha256"),
            Some("https://x/belt-macos-arm64.tar.gz.sha256")
        );
        assert_eq!(asset_url(&release, "belt-linux-x64.tar.gz"), None);
    }
}

#[cfg(all(test, unix))]
mod flow {
    //! End-to-end standalone upgrade against a local HTTP server: fake
    //! installed binary, fake release feed, real tar.gz asset with a real
    //! checksum sidecar.

    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;

    /// A one-thread HTTP server serving files out of `root`, exactly enough
    /// for curl: read the request head, reply with one file or a 404.
    fn serve(root: PathBuf) -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let mut buf = Vec::new();
                let mut chunk = [0u8; 512];
                while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                    match stream.read(&mut chunk) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => buf.extend_from_slice(&chunk[..n]),
                    }
                }
                let head = String::from_utf8_lossy(&buf);
                let path = head
                    .lines()
                    .next()
                    .and_then(|line| line.split_whitespace().nth(1))
                    .unwrap_or("/");
                let (code, body) = match std::fs::read(root.join(path.trim_start_matches('/'))) {
                    Ok(body) => ("200 OK", body),
                    Err(_) => ("404 Not Found", Vec::new()),
                };
                let _ = write!(
                    stream,
                    "HTTP/1.1 {code}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(&body);
                let _ = stream.flush();
            }
        });
        port
    }

    fn script(path: &Path, banner: &str) {
        std::fs::write(path, format!("#!/bin/sh\necho {banner}\n")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }

    #[test]
    fn standalone_update_swaps_in_the_new_release() {
        let platform = platform_tag().unwrap();
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let root =
            std::env::temp_dir().join(format!("belt-update-flow-{}-{nanos:x}", std::process::id()));
        let (dist, work) = (root.join("dist"), root.join("work"));
        std::fs::create_dir_all(&dist).unwrap();
        std::fs::create_dir_all(&work).unwrap();

        // The installed "tool": a script reporting an old version.
        let bin = root.join(bin_name("belt"));
        script(&bin, "belt 0.1.0");
        assert_eq!(local_version(&bin).as_deref(), Some("0.1.0"));

        // Build the fake release: a tar.gz holding the new binary plus a
        // real sha256 sidecar, exactly the shape CI uploads.
        let stage = root.join("stage");
        std::fs::create_dir_all(&stage).unwrap();
        script(&stage.join(bin_name("belt")), "belt 9.9.9");
        let asset = format!("{}-{}.tar.gz", bin_name("belt"), platform);
        let archive = dist.join(&asset);
        let tar = Command::new("tar")
            .args(["-czf"])
            .arg(&archive)
            .args(["-C", stage.to_str().unwrap()])
            .arg(bin_name("belt"))
            .status()
            .unwrap();
        assert!(tar.success(), "fixture tar failed");
        if let Some(sum) = sha256_of(&archive) {
            std::fs::write(
                dist.join(format!("{asset}.sha256")),
                format!("{sum}  {asset}\n"),
            )
            .unwrap();
        }

        let port = serve(dist);
        let releases: Vec<JsonValue> = parse(&format!(
            r#"[{{"tag_name":"belt-v9.9.9","assets":[
                {{"name":"{asset}","browser_download_url":"http://127.0.0.1:{port}/{asset}"}},
                {{"name":"{asset}.sha256","browser_download_url":"http://127.0.0.1:{port}/{asset}.sha256"}}
            ]}}]"#
        ))
        .unwrap()
        .as_array()
        .map(|array| array.to_vec())
        .unwrap();

        // Outdated: the swap happens and the binary reports the new version.
        update_one("belt", &bin, &platform, &releases, &work).unwrap();
        assert_eq!(local_version(&bin).as_deref(), Some("9.9.9"));
        assert!(
            !backup_path(&bin).exists(),
            "the moved-aside backup must be cleaned up"
        );

        // Up to date: a second run changes nothing.
        update_one("belt", &bin, &platform, &releases, &work).unwrap();
        assert_eq!(local_version(&bin).as_deref(), Some("9.9.9"));

        // Newer than the release: never downgrade.
        script(&bin, "belt 99.0.0");
        update_one("belt", &bin, &platform, &releases, &work).unwrap();
        assert_eq!(local_version(&bin).as_deref(), Some("99.0.0"));

        let _ = std::fs::remove_dir_all(&root);
    }
}
