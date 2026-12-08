//! Attach media (screenshots, GIFs, screencasts) to GitHub pull requests.

use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use local_common::Colour;

use crate::cli::AttachOpts;
use crate::gh::{self, PrRef};

pub(crate) const SUPPORTED_EXTENSIONS: &[&str] =
    &["png", "jpg", "jpeg", "webp", "gif", "mp4", "mov", "webm"];

pub(crate) const VIDEO_EXTENSIONS: &[&str] = &["mp4", "mov", "webm"];

const FFMPEG_FILTER: &str = "fps=8,scale=1080:-1:flags=lanczos";

/// Re-read attempts when the PR body changes between our read and our write.
const BODY_WRITE_ATTEMPTS: usize = 3;

/// Namespace for the per-invocation refs that hold a fetched asset branch.
const TEMP_REF_PREFIX: &str = "refs/belt-pr-attach";

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn unique_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{}-{nanos}-{seq}", std::process::id())
}

fn unique_temp_path(prefix: &str) -> PathBuf {
    std::env::temp_dir().join(format!("{prefix}-{}", unique_id()))
}

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn create(prefix: &str) -> Result<Self, String> {
        let path = unique_temp_path(prefix);
        // `create_dir` (not `_all`) fails on an existing path, so the guard
        // only ever removes a directory this invocation created.
        fs::create_dir(&path)
            .map_err(|e| format!("failed to create temp directory {}: {e}", path.display()))?;
        Ok(Self { path })
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn quiet_git(repo_root: &Path, args: &[&str]) {
    let _ = Command::new("git")
        .arg("-C")
        .arg(repo_root)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

struct WorktreeGuard {
    repo_root: PathBuf,
    worktree_dir: PathBuf,
    temp_branch: Option<String>,
    temp_ref: Option<String>,
    created: bool,
}

impl WorktreeGuard {
    fn new(repo_root: PathBuf, worktree_dir: PathBuf) -> Self {
        Self {
            repo_root,
            worktree_dir,
            temp_branch: None,
            temp_ref: None,
            created: false,
        }
    }
}

impl Drop for WorktreeGuard {
    fn drop(&mut self) {
        // Only tear down what this invocation created.
        if self.created {
            let dir = self.worktree_dir.to_string_lossy();
            quiet_git(&self.repo_root, &["worktree", "remove", "--force", &dir]);
            if self.worktree_dir.exists() {
                let _ = fs::remove_dir_all(&self.worktree_dir);
            }
        }
        if let Some(ref branch) = self.temp_branch {
            quiet_git(&self.repo_root, &["branch", "-D", branch]);
        }
        if let Some(ref temp_ref) = self.temp_ref {
            quiet_git(&self.repo_root, &["update-ref", "-d", temp_ref]);
        }
        quiet_git(&self.repo_root, &["worktree", "prune"]);
    }
}

/// Validate that `path` exists as a regular file and has a supported media extension.
/// Returns the lowercased extension without the leading dot.
pub(crate) fn validate_media_path(path: &Path, mp4_to_gif: bool) -> Result<String, String> {
    if !path.exists() {
        return Err(format!("file not found: {}", path.display()));
    }
    if !path.is_file() {
        return Err(format!("not a file: {}", path.display()));
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .filter(|e| !e.is_empty())
        .ok_or_else(|| {
            format!(
                "unsupported media file (missing extension): {}",
                path.display()
            )
        })?;

    if !SUPPORTED_EXTENSIONS.contains(&ext.as_str()) {
        return Err(format!(
            "unsupported media extension `.{ext}` (supported: {})",
            SUPPORTED_EXTENSIONS.join(", ")
        ));
    }

    if mp4_to_gif && !VIDEO_EXTENSIONS.contains(&ext.as_str()) {
        return Err(format!(
            "`--mp4-to-gif` only applies to video files ({}), got `.{ext}`",
            VIDEO_EXTENSIONS.join(", ")
        ));
    }

    Ok(ext)
}

/// Sanitize a file stem into a URL-safe, lowercase asset identifier.
pub(crate) fn sanitize_stem(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_dash = false;

    for ch in raw.chars() {
        let lower = ch.to_ascii_lowercase();
        if lower.is_ascii_alphanumeric() || lower == '_' {
            out.push(lower);
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }

    let trimmed = out.trim_matches(|c| c == '-' || c == '_');
    if trimmed.is_empty() {
        "media".to_string()
    } else {
        trimmed.to_string()
    }
}

/// First 12 hex chars of the file's git blob hash (`git hash-object`).
///
/// Git is already required, and its object hash is what makes a name safe to
/// reuse: the same bytes always map to the same name.
pub(crate) fn content_digest(repo_root: &Path, file: &Path) -> Result<String, String> {
    let file = file
        .to_str()
        .ok_or_else(|| format!("non-UTF-8 media path: {}", file.display()))?;
    let hash = run_git(repo_root, &["hash-object", "--", file])?;
    let hash = hash.trim();
    if hash.len() < 12 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!("unexpected `git hash-object` output: {hash}"));
    }
    Ok(hash[..12].to_string())
}

/// Build the published asset filename: `pr-<number>-<stem>-<digest>.<ext>`.
///
/// The digest keeps different bytes under the same stem at different URLs, so
/// attaching a new `demo.png` never rewrites an earlier embed.
pub(crate) fn asset_filename(pr_number: u64, source: &Path, ext: &str, digest: &str) -> String {
    let stem = source
        .file_stem()
        .and_then(|s| s.to_str())
        .map_or_else(|| "media".to_string(), sanitize_stem);
    let ext = ext.to_ascii_lowercase();
    format!("pr-{pr_number}-{stem}-{digest}.{ext}")
}

/// Build a safe markdown alt text from the source file stem.
pub(crate) fn alt_text(source: &Path, fallback: &str) -> String {
    let raw = source
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(fallback);
    let cleaned: String = raw
        .chars()
        .map(|c| match c {
            '[' | ']' | '\r' | '\n' => ' ',
            other => other,
        })
        .collect();
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        fallback.to_string()
    } else {
        collapsed
    }
}

/// Percent-encode each `/`-separated segment so `#`, `?`, spaces etc. in a
/// branch name stay path data instead of becoming URL syntax.
fn encode_path(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for b in path.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' => {
                out.push(b as char);
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Build the raw GitHub blob URL for an uploaded asset.
pub(crate) fn asset_url(pr: &PrRef, branch: &str, filename: &str) -> String {
    format!(
        "https://{}/{}/{}/blob/{}/{filename}?raw=true",
        pr.host,
        pr.owner,
        pr.repo,
        encode_path(branch)
    )
}

/// Build the markdown embed for an uploaded asset.
///
/// Images embed inline. Video is a plain link: GitHub does not render a video
/// from `![]()`, so an image embed would show as a broken image.
pub(crate) fn markdown_embed(alt: &str, url: &str, is_video: bool) -> String {
    if is_video {
        format!("[{alt}]({url})")
    } else {
        format!("![{alt}]({url})")
    }
}

fn extract_embed_url(embed: &str) -> Option<&str> {
    let start = embed.find("](")?;
    let rest = &embed[start + 2..];
    let end = rest.rfind(')')?;
    Some(&rest[..end])
}

#[derive(Clone, Copy)]
struct Fence {
    ch: char,
    len: usize,
}

/// Advance `state` over one trimmed line. Returns true if the line is a fence
/// delimiter. A fence closes only on the same character, at least as long as
/// the opener, with nothing after it (`CommonMark`).
fn step_fence(state: &mut Option<Fence>, trimmed: &str) -> bool {
    let Some(ch) = trimmed.chars().next().filter(|c| matches!(c, '`' | '~')) else {
        return false;
    };
    let len = trimmed.chars().take_while(|&c| c == ch).count();
    if len < 3 {
        return false;
    }
    let rest = &trimmed[len..];
    match *state {
        Some(open) => {
            if open.ch == ch && len >= open.len && rest.trim().is_empty() {
                *state = None;
                true
            } else {
                false
            }
        }
        None => {
            // A backtick fence's info string may not contain a backtick.
            if ch == '`' && rest.contains('`') {
                return false;
            }
            *state = Some(Fence { ch, len });
            true
        }
    }
}

fn is_level1_or_2_heading(trimmed: &str) -> bool {
    trimmed.starts_with("# ") || trimmed.starts_with("## ")
}

/// A line that is exactly one markdown image/link whose destination is `(url)`:
/// `[label](url)` or `![label](url)`, with the label's brackets balanced and
/// nothing before or after.
fn is_standalone_embed_of(line: &str, url_needle: &str) -> bool {
    let t = line.trim();
    let t = t.strip_prefix('!').unwrap_or(t);
    if !t.starts_with('[') {
        return false;
    }
    let mut depth = 0usize;
    let mut escaped = false;
    for (i, c) in t.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match c {
            '\\' => escaped = true,
            '[' => depth += 1,
            ']' => {
                depth -= 1;
                if depth == 0 {
                    return &t[i + 1..] == url_needle;
                }
            }
            _ => {}
        }
    }
    false
}

/// Names this tool publishes: `pr-<number>-…` with a supported media extension,
/// flat (no directories).
fn is_asset_name(name: &str) -> bool {
    let ext_ok = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| SUPPORTED_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()));
    let prefix_ok = name.strip_prefix("pr-").is_some_and(|rest| {
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        digits > 0 && rest.as_bytes().get(digits) == Some(&b'-')
    });
    prefix_ok && ext_ok && !name.contains('/')
}

const UNCLOSED_FENCE: &str = "PR body has an unclosed code fence; fix it or use `--comment`";

/// Splice `embed` into the `## <section>` block of a PR markdown body.
///
/// - Creates `## <section>` at the end of the body if it does not exist.
/// - If `## <section>` already exists, replaces a standalone embed of the same
///   URL in place (idempotent re-attach) or appends `embed` inside that section
///   while preserving surrounding sections.
/// - Ignores headings and embeds inside fenced code blocks.
/// - Fails rather than append inside an unclosed code fence.
pub(crate) fn splice_markdown_section(
    body: &str,
    section: &str,
    embed: &str,
) -> Result<String, String> {
    let normalized = body.replace("\r\n", "\n");
    let target_heading = format!("## {}", section.trim());

    if normalized.trim().is_empty() {
        return Ok(format!("{target_heading}\n\n{embed}\n"));
    }

    let lines: Vec<&str> = normalized.lines().collect();
    let mut fence: Option<Fence> = None;
    let mut section_start: Option<usize> = None;

    for (idx, line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        if step_fence(&mut fence, trimmed) {
            continue;
        }
        if fence.is_none() && trimmed == target_heading {
            section_start = Some(idx);
            break;
        }
    }

    let Some(start) = section_start else {
        if fence.is_some() {
            return Err(UNCLOSED_FENCE.to_string());
        }
        let trimmed_body = normalized.trim_end();
        return Ok(format!("{trimmed_body}\n\n{target_heading}\n\n{embed}\n"));
    };

    let mut end = lines.len();
    fence = None;
    for (idx, line) in lines.iter().enumerate().skip(start + 1) {
        let trimmed = line.trim();
        if step_fence(&mut fence, trimmed) {
            continue;
        }
        if fence.is_none() && is_level1_or_2_heading(trimmed) {
            end = idx;
            break;
        }
    }
    if fence.is_some() {
        return Err(UNCLOSED_FENCE.to_string());
    }

    // Trim leading/trailing blank lines inside the matched section.
    let mut inner_start = start + 1;
    while inner_start < end && lines[inner_start].trim().is_empty() {
        inner_start += 1;
    }
    let mut inner_end = end;
    while inner_end > inner_start && lines[inner_end - 1].trim().is_empty() {
        inner_end -= 1;
    }

    let url_needle = extract_embed_url(embed).map(|u| format!("({u})"));
    let mut section_lines: Vec<String> = lines[inner_start..inner_end]
        .iter()
        .map(|s| (*s).to_string())
        .collect();

    let mut replaced = false;
    let mut in_fence: Option<Fence> = None;
    for line in &mut section_lines {
        if step_fence(&mut in_fence, line.trim()) || in_fence.is_some() {
            continue;
        }
        if url_needle
            .as_deref()
            .is_some_and(|needle| is_standalone_embed_of(line, needle))
        {
            *line = embed.to_string();
            replaced = true;
            break;
        }
    }
    if !replaced {
        section_lines.push(embed.to_string());
    }

    let mut out = String::new();

    let mut before_end = start;
    while before_end > 0 && lines[before_end - 1].trim().is_empty() {
        before_end -= 1;
    }
    if before_end > 0 {
        out.push_str(&lines[..before_end].join("\n"));
        out.push_str("\n\n");
    }

    out.push_str(&target_heading);
    out.push_str("\n\n");
    out.push_str(&section_lines.join("\n"));

    let mut after_start = end;
    while after_start < lines.len() && lines[after_start].trim().is_empty() {
        after_start += 1;
    }
    if after_start < lines.len() {
        let mut after_end = lines.len();
        while after_end > after_start && lines[after_end - 1].trim().is_empty() {
            after_end -= 1;
        }
        out.push_str("\n\n");
        out.push_str(&lines[after_start..after_end].join("\n"));
    }

    out.push('\n');
    Ok(out)
}

fn run_git(repo: &Path, args: &[&str]) -> Result<String, String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| {
            if e.kind() == ErrorKind::NotFound {
                "`git` not found on PATH".to_string()
            } else {
                format!("failed to run `git`: {e}")
            }
        })?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            format!("`git {}` exited with {}", args.join(" "), output.status)
        } else {
            stderr
        });
    }

    String::from_utf8(output.stdout).map_err(|e| format!("`git` emitted non-UTF-8 output: {e}"))
}

fn find_repo_root() -> Result<PathBuf, String> {
    let cwd =
        std::env::current_dir().map_err(|e| format!("failed to read current directory: {e}"))?;
    let root = run_git(&cwd, &["rev-parse", "--show-toplevel"])
        .map_err(|e| format!("`attach` must be run inside a git repository: {e}"))?;
    // Strip only git's line terminator: spaces are legal at the end of a path.
    Ok(PathBuf::from(root.trim_end_matches(['\n', '\r'])))
}

/// Split a git remote URL into lowercase `(host, owner, repo)`.
///
/// Handles `https://host/o/r(.git)`, `ssh://git@host(:port)/o/r.git` and the
/// scp form `git@host:o/r.git`.
fn remote_slug(url: &str) -> Option<(String, String, String)> {
    let url = url.trim();
    let (authority, path) = if let Some((_, rest)) = url.split_once("://") {
        rest.split_once('/')?
    } else {
        url.split_once(':')?
    };
    let host = authority.rsplit('@').next()?;
    let host = if url.contains("://") {
        host.split(':').next()?
    } else {
        host
    };
    let path = path.trim_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    let (owner, repo) = path.split_once('/')?;
    if host.is_empty() || owner.is_empty() || repo.is_empty() || repo.contains('/') {
        return None;
    }
    Some((
        host.to_ascii_lowercase(),
        owner.to_ascii_lowercase(),
        repo.to_ascii_lowercase(),
    ))
}

/// Pick the git remote whose fetch URL and every push URL are the PR's
/// repository, preferring `origin`.
fn select_remote(repo_root: &Path, pr: &PrRef) -> Result<String, String> {
    let want = (
        pr.host.to_ascii_lowercase(),
        pr.owner.to_ascii_lowercase(),
        pr.repo.to_ascii_lowercase(),
    );
    let listing = run_git(repo_root, &["remote"])?;
    let mut names: Vec<&str> = listing.lines().map(str::trim).collect();
    names.sort_by_key(|n| *n != "origin");

    // Git fetches from the fetch URL and pushes to *every* push URL, so all of
    // them must be the PR's repository, not just the first.
    let all_match = |name: &str, extra: &[&str]| -> bool {
        let mut args = vec!["remote", "get-url"];
        args.extend_from_slice(extra);
        args.extend(["--all", name]);
        run_git(repo_root, &args).is_ok_and(|urls| {
            let mut lines = urls.lines().peekable();
            lines.peek().is_some() && lines.all(|u| remote_slug(u).as_ref() == Some(&want))
        })
    };

    for name in names.into_iter().filter(|n| !n.is_empty()) {
        if all_match(name, &[]) && all_match(name, &["--push"]) {
            return Ok(name.to_string());
        }
    }
    Err(format!(
        "no git remote points at {}; run from a clone of that repository",
        pr.repo_spec()
    ))
}

fn run_ffmpeg(args: &[&str]) -> Result<(), String> {
    let output = Command::new("ffmpeg")
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| {
            if e.kind() == ErrorKind::NotFound {
                "`ffmpeg` not found on PATH — install ffmpeg to use `--mp4-to-gif`".to_string()
            } else {
                format!("failed to run `ffmpeg`: {e}")
            }
        })?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            format!("`ffmpeg` exited with {}", output.status)
        } else {
            format!("`ffmpeg` failed: {stderr}")
        });
    }
    Ok(())
}

/// Transcode a video file into a 2-pass palette-optimized GIF inside `work_dir`.
pub(crate) fn transcode_to_gif(input: &Path, work_dir: &Path) -> Result<PathBuf, String> {
    let input_str = input
        .to_str()
        .ok_or_else(|| format!("non-UTF-8 input path: {}", input.display()))?;
    let palette_path = work_dir.join("palette.png");
    let palette_str = palette_path
        .to_str()
        .ok_or_else(|| "non-UTF-8 temp palette path".to_string())?;
    let gif_path = work_dir.join("output.gif");
    let gif_str = gif_path
        .to_str()
        .ok_or_else(|| "non-UTF-8 temp gif path".to_string())?;

    let pass1_vf = format!("{FFMPEG_FILTER},palettegen");
    run_ffmpeg(&["-y", "-i", input_str, "-vf", &pass1_vf, palette_str])?;

    let pass2_lavfi = format!("{FFMPEG_FILTER} [x]; [x][1:v] paletteuse");
    run_ffmpeg(&[
        "-y",
        "-i",
        input_str,
        "-i",
        palette_str,
        "-lavfi",
        &pass2_lavfi,
        gif_str,
    ])?;

    Ok(gif_path)
}

/// Publish `src_file` to `<remote>/<branch>` as `dest_filename` using a temporary
/// `git worktree` that is always cleaned up on drop.
///
/// The existing branch is fetched into an operation-specific ref (never
/// `FETCH_HEAD`, which any concurrent fetch can overwrite) and pushed back
/// without force, so a concurrent remote change makes the push fail instead of
/// being overwritten.
///
/// Returns `Ok(true)` if a new commit was pushed, or `Ok(false)` if the exact
/// file contents were already present on `<remote>/<branch>`.
pub(crate) fn publish_to_branch(
    repo_root: &Path,
    remote: &str,
    branch: &str,
    src_file: &Path,
    dest_filename: &str,
    pr_number: u64,
) -> Result<bool, String> {
    let wt_dir = unique_temp_path("belt-pr-attach-wt");
    let wt_str = wt_dir
        .to_str()
        .ok_or_else(|| "non-UTF-8 temp worktree path".to_string())?
        .to_string();
    let mut guard = WorktreeGuard::new(repo_root.to_path_buf(), wt_dir.clone());

    let remote_ref = format!("refs/heads/{branch}");
    let remote_check = run_git(repo_root, &["ls-remote", "--heads", remote, &remote_ref])?;

    if !remote_check.trim().is_empty() {
        let temp_ref = format!("{TEMP_REF_PREFIX}/{}", unique_id());
        let refspec = format!("{remote_ref}:{temp_ref}");
        run_git(repo_root, &["fetch", remote, &refspec])?;
        guard.temp_ref = Some(temp_ref.clone());
        // Reuse only a branch that is already an asset branch: `--branch` must
        // never turn another PR's head (or any code branch) into a media dump.
        let files = run_git(repo_root, &["ls-tree", "-r", "--name-only", &temp_ref])?;
        if let Some(stray) = files.lines().find(|f| !is_asset_name(f)) {
            return Err(format!(
                "`{remote}/{branch}` is not an asset branch (found `{stray}`); pick another `--branch`"
            ));
        }
        run_git(
            repo_root,
            &["worktree", "add", "--detach", &wt_str, &temp_ref],
        )?;
        guard.created = true;
    } else {
        let temp_branch = format!("belt-pr-attach-{}", unique_id());
        run_git(
            repo_root,
            &["worktree", "add", "--orphan", "-b", &temp_branch, &wt_str],
        )?;
        guard.created = true;
        guard.temp_branch = Some(temp_branch);
    }

    let dest_path = wt_dir.join(dest_filename);
    // The branch may already hold a symlink at this name; `copy` would write
    // through it, so drop the entry first.
    if let Ok(meta) = fs::symlink_metadata(&dest_path) {
        if meta.is_file() {
            // Names embed a content hash, so a regular file here has the same
            // bytes unless something is wrong; never replace different bytes.
            let same = fs::read(&dest_path).ok() == fs::read(src_file).ok();
            return if same {
                Ok(false)
            } else {
                Err(format!(
                    "`{remote}/{branch}` already has a different `{dest_filename}`; refusing to overwrite"
                ))
            };
        }
        fs::remove_file(&dest_path)
            .map_err(|e| format!("failed to replace {}: {e}", dest_path.display()))?;
    }
    fs::copy(src_file, &dest_path).map_err(|e| {
        format!(
            "failed to copy {} to {}: {e}",
            src_file.display(),
            dest_path.display()
        )
    })?;

    run_git(&wt_dir, &["add", "--", dest_filename])?;

    // Skip commit/push if the exact asset is already present on the branch.
    let diff_status = Command::new("git")
        .arg("-C")
        .arg(&wt_dir)
        .args(["diff", "--cached", "--quiet"])
        .stdin(Stdio::null())
        .status()
        .map_err(|e| format!("failed to check staged changes: {e}"))?;
    if diff_status.success() {
        return Ok(false);
    }

    let commit_msg = format!("Attach {dest_filename} for PR #{pr_number}");
    run_git(&wt_dir, &["commit", "--no-verify", "-m", &commit_msg])?;

    let push_spec = format!("HEAD:{remote_ref}");
    run_git(&wt_dir, &["push", remote, &push_spec])?;

    Ok(true)
}

/// Splice `embed` into the PR body, re-reading just before the write so an edit
/// made in between (e.g. a bot rewriting its summary block) is not clobbered.
/// `gh` has no conditional edit, so a small window remains; after
/// [`BODY_WRITE_ATTEMPTS`] changing reads we give up and point at `--comment`.
fn embed_into_body(
    selector: &str,
    repo_spec: &str,
    section: &str,
    embed: &str,
) -> Result<(), String> {
    let (t, r) = (Some(selector), Some(repo_spec));
    for _ in 0..BODY_WRITE_ATTEMPTS {
        let before = gh::fetch_pr_body(t, r)?;
        let updated = splice_markdown_section(&before, section, embed)?;
        if gh::fetch_pr_body(t, r)? != before {
            continue;
        }
        return gh::edit_pr_body(t, r, &updated);
    }
    Err(format!(
        "PR body kept changing during {BODY_WRITE_ATTEMPTS} attempts; retry or use `--comment`"
    ))
}

/// Execute `belt-pr attach`.
pub(crate) fn run_attach(
    target: Option<&str>,
    repo: Option<&str>,
    opts: &AttachOpts,
    c: &Colour,
    out: &mut impl Write,
) -> Result<(), String> {
    let source_ext = validate_media_path(&opts.file, opts.mp4_to_gif)?;
    let repo_root = find_repo_root()?;
    let pr = gh::fetch_pr_ref(target, repo)?;

    // The asset branch takes plain media commits; never the PR's own branch.
    if opts.branch == pr.head_ref || opts.branch == pr.base_ref {
        return Err(format!(
            "`--branch {}` is the PR's {} branch; pick a dedicated asset branch",
            opts.branch,
            if opts.branch == pr.head_ref {
                "head"
            } else {
                "base"
            }
        ));
    }

    // Held to the end of the scope: dropping it deletes the GIF.
    let transcode_dir = if opts.mp4_to_gif {
        Some(TempDirGuard::create("belt-pr-attach-gif")?)
    } else {
        None
    };
    let (upload_path, output_ext) = match &transcode_dir {
        Some(dir) => (transcode_to_gif(&opts.file, dir.path())?, "gif".to_string()),
        None => (opts.file.clone(), source_ext),
    };

    let digest = content_digest(&repo_root, &upload_path)?;
    let filename = asset_filename(pr.number, &opts.file, &output_ext, &digest);
    let alt = alt_text(&opts.file, &filename);
    let url = asset_url(&pr, &opts.branch, &filename);
    let embed = markdown_embed(&alt, &url, VIDEO_EXTENSIONS.contains(&output_ext.as_str()));

    // Pin every call to the PR resolved above, not to whatever the current
    // branch resolves to by the time each call runs.
    let selector = pr.number.to_string();
    let repo_spec = pr.repo_spec();

    // Fail on a body we cannot splice before anything is pushed.
    if !opts.comment {
        let body = gh::fetch_pr_body(Some(&selector), Some(&repo_spec))?;
        splice_markdown_section(&body, &opts.section, &embed)?;
    }

    let remote = select_remote(&repo_root, &pr)?;
    let pushed = publish_to_branch(
        &repo_root,
        &remote,
        &opts.branch,
        &upload_path,
        &filename,
        pr.number,
    )?;

    if opts.comment {
        gh::post_pr_comment(Some(&selector), Some(&repo_spec), &embed)?;
    } else {
        embed_into_body(&selector, &repo_spec, &opts.section, &embed)?;
    }

    // The GitHub mutation already succeeded: a failed status write must not
    // turn into a reported failure (and a duplicate comment on retry).
    let status_note = if pushed { "uploaded" } else { "unchanged" };
    let target_desc = if opts.comment {
        format!("commented on PR #{}", pr.number)
    } else {
        format!("updated ## {} in PR #{}", opts.section, pr.number)
    };
    let _ = writeln!(out, "{} {filename} ({status_note}) → {url}", c.green("✓"));
    let _ = writeln!(out, "  {target_desc}");

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_pr() -> PrRef {
        PrRef {
            host: "github.com".to_string(),
            owner: "acme".to_string(),
            repo: "app".to_string(),
            number: 42,
            head_ref: "feat/x".to_string(),
            base_ref: "main".to_string(),
        }
    }

    #[test]
    fn sanitizes_stems() {
        assert_eq!(sanitize_stem("Demo Screenshot (1)"), "demo-screenshot-1");
        assert_eq!(sanitize_stem("  my_clip--v2!  "), "my_clip-v2");
        assert_eq!(sanitize_stem("!!!"), "media");
        assert_eq!(sanitize_stem(""), "media");
        assert_eq!(sanitize_stem("Clean_Name-99"), "clean_name-99");
    }

    #[test]
    fn digest_separates_contents() {
        let dir = TempDirGuard::create("belt-pr-digest-test").unwrap();
        let (a, b, c) = (
            dir.path().join("a"),
            dir.path().join("b"),
            dir.path().join("c"),
        );
        fs::write(&a, b"same").unwrap();
        fs::write(&b, b"same").unwrap();
        fs::write(&c, b"other").unwrap();
        let d = |f: &Path| content_digest(dir.path(), f).unwrap();
        assert_eq!(d(&a), d(&b));
        assert_ne!(d(&a), d(&c));
        assert_eq!(d(&a).len(), 12);
    }

    #[test]
    fn asset_names_are_flat_pr_media() {
        assert!(is_asset_name("pr-7-shot-0a1b2c3d4e5f.png"));
        assert!(is_asset_name("pr-12-clip.GIF"));
        assert!(!is_asset_name("README.md"));
        assert!(!is_asset_name("src/pr-7-x.png"));
        assert!(!is_asset_name("pr-x-shot.png"));
        assert!(!is_asset_name("pr-7x.png"));
        assert!(!is_asset_name("pr-7-notes.txt"));
    }

    #[test]
    fn builds_asset_filename_and_url_and_embed() {
        let pr = sample_pr();
        let name = asset_filename(
            pr.number,
            Path::new("/tmp/My Demo (2).PNG"),
            "png",
            "0a1b2c3d4e5f",
        );
        assert_eq!(name, "pr-42-my-demo-2-0a1b2c3d4e5f.png");

        let url = asset_url(&pr, "pr-assets", &name);
        assert_eq!(
            url,
            "https://github.com/acme/app/blob/pr-assets/pr-42-my-demo-2-0a1b2c3d4e5f.png?raw=true"
        );

        let alt = alt_text(Path::new("/tmp/My [Demo]\n(2).PNG"), &name);
        assert_eq!(alt, "My Demo (2)");
        assert_eq!(
            markdown_embed(&alt, &url, false),
            "![My Demo (2)](https://github.com/acme/app/blob/pr-assets/pr-42-my-demo-2-0a1b2c3d4e5f.png?raw=true)"
        );
    }

    #[test]
    fn video_embeds_as_link_not_image() {
        assert_eq!(
            markdown_embed("clip", "https://x/y.mp4", true),
            "[clip](https://x/y.mp4)"
        );
    }

    #[test]
    fn asset_url_encodes_branch_but_keeps_slashes() {
        let url = asset_url(&sample_pr(), "a#b/c d?", "f.png");
        assert_eq!(
            url,
            "https://github.com/acme/app/blob/a%23b/c%20d%3F/f.png?raw=true"
        );
    }

    #[test]
    fn parses_remote_urls() {
        let want = Some((
            "github.com".to_string(),
            "acme".to_string(),
            "app".to_string(),
        ));
        for url in [
            "https://github.com/acme/app.git",
            "https://github.com/Acme/App/",
            "https://user:tok@github.com/acme/app",
            "git@github.com:acme/app.git",
            "ssh://git@github.com:22/acme/app.git",
        ] {
            assert_eq!(remote_slug(url), want, "{url}");
        }
        assert_eq!(remote_slug("/tmp/origin.git"), None);
        assert_eq!(remote_slug("https://github.com/acme"), None);
        assert_eq!(remote_slug("https://github.com/a/b/c"), None);
    }

    #[test]
    fn validates_media_extensions_and_mp4_to_gif() {
        let dir = TempDirGuard::create("belt-pr-ext-test").unwrap();

        for ext in SUPPORTED_EXTENSIONS {
            let file = dir.path().join(format!("sample.{ext}"));
            fs::write(&file, b"bytes").unwrap();
            assert_eq!(validate_media_path(&file, false).unwrap(), *ext);
        }

        let upper = dir.path().join("SHOT.PNG");
        fs::write(&upper, b"bytes").unwrap();
        assert_eq!(validate_media_path(&upper, false).unwrap(), "png");
        assert!(validate_media_path(&upper, true).is_err());

        let mp4 = dir.path().join("clip.MP4");
        fs::write(&mp4, b"bytes").unwrap();
        assert_eq!(validate_media_path(&mp4, true).unwrap(), "mp4");

        let bad = dir.path().join("notes.txt");
        fs::write(&bad, b"text").unwrap();
        assert!(validate_media_path(&bad, false).is_err());

        let no_ext = dir.path().join("README");
        fs::write(&no_ext, b"text").unwrap();
        assert!(validate_media_path(&no_ext, false).is_err());

        assert!(validate_media_path(&dir.path().join("missing.png"), false).is_err());
        assert!(validate_media_path(dir.path(), false).is_err());
    }

    const E1: &str = "![one](https://github.com/o/r/blob/pr-assets/pr-1-one.png?raw=true)";
    const E2: &str = "![two](https://github.com/o/r/blob/pr-assets/pr-1-two.png?raw=true)";

    #[test]
    fn splice_into_empty_body() {
        assert_eq!(
            splice_markdown_section("", "Media", E1).unwrap(),
            format!("## Media\n\n{E1}\n")
        );
        assert_eq!(
            splice_markdown_section("   \n\n  ", "Media", E1).unwrap(),
            format!("## Media\n\n{E1}\n")
        );
    }

    #[test]
    fn splice_appends_new_section_when_missing() {
        let body = "## Summary\n\nFixes login flow.\n\n";
        assert_eq!(
            splice_markdown_section(body, "Media", E1).unwrap(),
            format!("## Summary\n\nFixes login flow.\n\n## Media\n\n{E1}\n")
        );
    }

    #[test]
    fn splice_populates_empty_existing_section_preserving_following_sections() {
        let body = "## Summary\n\nHi\n\n## Media\n\n## Testing\n\ncargo test\n";
        assert_eq!(
            splice_markdown_section(body, "Media", E1).unwrap(),
            format!("## Summary\n\nHi\n\n## Media\n\n{E1}\n\n## Testing\n\ncargo test\n")
        );
    }

    #[test]
    fn splice_appends_second_asset_and_replaces_same_url_idempotently() {
        let body = format!("## Summary\n\nHi\n\n## Media\n\n{E1}\n\n## Notes\n\nDone\n");

        let with_two = splice_markdown_section(&body, "Media", E2).unwrap();
        assert_eq!(
            with_two,
            format!("## Summary\n\nHi\n\n## Media\n\n{E1}\n{E2}\n\n## Notes\n\nDone\n")
        );

        let updated1 =
            "![one updated](https://github.com/o/r/blob/pr-assets/pr-1-one.png?raw=true)";
        let replaced = splice_markdown_section(&with_two, "Media", updated1).unwrap();
        assert_eq!(
            replaced,
            format!("## Summary\n\nHi\n\n## Media\n\n{updated1}\n{E2}\n\n## Notes\n\nDone\n")
        );
    }

    #[test]
    fn splice_keeps_prose_that_merely_mentions_the_url() {
        let url = extract_embed_url(E1).unwrap();
        let body = format!("## Media\n\nSee ({url}) for the old shot, before.\n");
        assert_eq!(
            splice_markdown_section(&body, "Media", E1).unwrap(),
            format!("## Media\n\nSee ({url}) for the old shot, before.\n{E1}\n")
        );
    }

    #[test]
    fn splice_does_not_replace_lines_with_other_content() {
        let url = extract_embed_url(E1).unwrap();
        let line = format!("![old](v) See [prior result]({url})");
        let body = format!("## Media\n\n{line}\n");
        assert_eq!(
            splice_markdown_section(&body, "Media", E1).unwrap(),
            format!("## Media\n\n{line}\n{E1}\n")
        );
    }

    #[test]
    fn standalone_embed_is_exactly_one_link() {
        let n = "(u)";
        assert!(is_standalone_embed_of("![a](u)", n));
        assert!(is_standalone_embed_of("  [a](u)  ", n));
        assert!(is_standalone_embed_of("![a [b]](u)", n));
        assert!(!is_standalone_embed_of("![old] See [prior result](u)", n));
        assert!(!is_standalone_embed_of(
            "![old](v) See [prior result](u)",
            n
        ));
        assert!(!is_standalone_embed_of("text ![a](u)", n));
        assert!(!is_standalone_embed_of("![a](u) text", n));
        assert!(!is_standalone_embed_of("![a](v)", n));
        assert!(!is_standalone_embed_of("[unclosed (u)", n));
    }

    #[test]
    fn splice_ignores_embeds_inside_fences() {
        let body = format!("## Media\n\n```md\n{E1}\n```\n");
        assert_eq!(
            splice_markdown_section(&body, "Media", E1).unwrap(),
            format!("## Media\n\n```md\n{E1}\n```\n{E1}\n")
        );
    }

    #[test]
    fn splice_ignores_headings_inside_fenced_code_blocks() {
        let body = "Example:\n```markdown\n## Media\n```\n";
        assert_eq!(
            splice_markdown_section(body, "Media", E1).unwrap(),
            format!("Example:\n```markdown\n## Media\n```\n\n## Media\n\n{E1}\n")
        );
    }

    #[test]
    fn splice_respects_fence_length_and_char() {
        // The inner ``` does not close the 4-backtick fence; ~~~ cannot either.
        let body = "````md\n```\n## Media\n~~~\n````\n";
        assert_eq!(
            splice_markdown_section(body, "Media", E1).unwrap(),
            format!("{body}\n## Media\n\n{E1}\n")
        );
    }

    #[test]
    fn splice_refuses_unclosed_fence() {
        assert!(splice_markdown_section("text\n```\ncode\n", "Media", E1).is_err());
        assert!(splice_markdown_section("## Media\n\n```\ncode\n", "Media", E1).is_err());
    }

    #[test]
    fn splice_handles_crlf_and_subheadings_inside_section() {
        let body = "## Media\r\n\r\n### Before\r\n\r\n![old](u0)\r\n\r\n## Next\r\n\r\nTail\r\n";
        let embed = "![new](u1)";
        assert_eq!(
            splice_markdown_section(body, "Media", embed).unwrap(),
            "## Media\n\n### Before\n\n![old](u0)\n![new](u1)\n\n## Next\n\nTail\n"
        );
    }

    fn git_fixture(dir: &TempDirGuard) -> (PathBuf, PathBuf) {
        let bare = dir.path().join("origin.git");
        let work = dir.path().join("repo");
        fs::create_dir_all(&bare).unwrap();
        fs::create_dir_all(&work).unwrap();

        run_git(&bare, &["init", "--bare"]).unwrap();
        run_git(&work, &["init"]).unwrap();
        run_git(&work, &["config", "user.name", "Test User"]).unwrap();
        run_git(&work, &["config", "user.email", "test@example.com"]).unwrap();
        run_git(&work, &["config", "commit.gpgsign", "false"]).unwrap();
        run_git(&work, &["remote", "add", "origin", bare.to_str().unwrap()]).unwrap();

        fs::write(work.join("README.md"), b"hello\n").unwrap();
        run_git(&work, &["add", "README.md"]).unwrap();
        run_git(&work, &["commit", "-m", "initial"]).unwrap();
        (bare, work)
    }

    #[test]
    fn publish_to_branch_creates_orphan_then_updates_and_cleans_up_worktrees() {
        let dir = TempDirGuard::create("belt-pr-git-test").unwrap();
        let (bare, work) = git_fixture(&dir);

        let asset1 = dir.path().join("shot1.png");
        fs::write(&asset1, b"png-bytes-1").unwrap();

        // First publish: creates orphan `pr-assets` on origin.
        let pushed1 =
            publish_to_branch(&work, "origin", "pr-assets", &asset1, "pr-7-shot1.png", 7).unwrap();
        assert!(pushed1);

        // Re-publishing identical bytes is a clean no-op.
        let pushed_dup =
            publish_to_branch(&work, "origin", "pr-assets", &asset1, "pr-7-shot1.png", 7).unwrap();
        assert!(!pushed_dup);

        // Second publish: updates existing `pr-assets` branch on origin.
        let asset2 = dir.path().join("shot2.png");
        fs::write(&asset2, b"png-bytes-2").unwrap();
        let pushed2 =
            publish_to_branch(&work, "origin", "pr-assets", &asset2, "pr-7-shot2.png", 7).unwrap();
        assert!(pushed2);

        // Both files exist on origin's pr-assets branch.
        let tree = run_git(&bare, &["ls-tree", "--name-only", "refs/heads/pr-assets"]).unwrap();
        let names: Vec<&str> = tree.lines().collect();
        assert_eq!(names, vec!["pr-7-shot1.png", "pr-7-shot2.png"]);

        // No leftover worktrees, temp branches or temp refs in the working repo.
        let wt_list = run_git(&work, &["worktree", "list", "--porcelain"]).unwrap();
        assert_eq!(wt_list.matches("worktree ").count(), 1);
        let branches = run_git(&work, &["branch", "--list", "belt-pr-attach-*"]).unwrap();
        assert!(branches.trim().is_empty());
        let refs = run_git(&work, &["for-each-ref", TEMP_REF_PREFIX]).unwrap();
        assert!(refs.trim().is_empty());
    }

    #[test]
    fn publish_refuses_a_branch_that_is_not_an_asset_branch() {
        let dir = TempDirGuard::create("belt-pr-branch-test").unwrap();
        let (_, work) = git_fixture(&dir);
        run_git(&work, &["push", "origin", "HEAD:refs/heads/some-pr-head"]).unwrap();

        let asset = dir.path().join("shot.png");
        fs::write(&asset, b"png").unwrap();
        let err = publish_to_branch(&work, "origin", "some-pr-head", &asset, "pr-1-shot.png", 1)
            .unwrap_err();
        assert!(err.contains("not an asset branch"), "{err}");
        assert!(err.contains("README.md"), "{err}");
    }

    #[test]
    fn publish_refuses_to_overwrite_different_bytes() {
        let dir = TempDirGuard::create("belt-pr-overwrite-test").unwrap();
        let (_, work) = git_fixture(&dir);

        let first = dir.path().join("first.png");
        fs::write(&first, b"one").unwrap();
        publish_to_branch(&work, "origin", "pr-assets", &first, "pr-1-x.png", 1).unwrap();

        let second = dir.path().join("second.png");
        fs::write(&second, b"two").unwrap();
        let err =
            publish_to_branch(&work, "origin", "pr-assets", &second, "pr-1-x.png", 1).unwrap_err();
        assert!(err.contains("refusing to overwrite"), "{err}");
    }

    #[test]
    fn select_remote_requires_every_fetch_and_push_url_to_match() {
        let dir = TempDirGuard::create("belt-pr-urls-test").unwrap();
        let (_, work) = git_fixture(&dir);
        let ok = "git@github.com:acme/app.git";
        let other = "git@github.com:me/elsewhere.git";

        // Fetch URL matches, but a second push URL points elsewhere.
        run_git(&work, &["remote", "add", "multi", ok]).unwrap();
        run_git(&work, &["remote", "set-url", "--push", "multi", ok]).unwrap();
        run_git(
            &work,
            &["remote", "set-url", "--add", "--push", "multi", other],
        )
        .unwrap();
        assert!(select_remote(&work, &sample_pr()).is_err());

        // Push URL matches, but the fetch URL points elsewhere.
        run_git(&work, &["remote", "remove", "multi"]).unwrap();
        run_git(&work, &["remote", "add", "split", other]).unwrap();
        run_git(&work, &["remote", "set-url", "--push", "split", ok]).unwrap();
        assert!(select_remote(&work, &sample_pr()).is_err());

        // Both agree: selected.
        run_git(&work, &["remote", "set-url", "split", ok]).unwrap();
        assert_eq!(select_remote(&work, &sample_pr()).unwrap(), "split");
    }

    #[test]
    fn select_remote_matches_the_prs_repository() {
        let dir = TempDirGuard::create("belt-pr-remote-test").unwrap();
        let (_, work) = git_fixture(&dir);

        // `origin` is a local path: no match, so no upload target.
        assert!(select_remote(&work, &sample_pr()).is_err());

        run_git(
            &work,
            &["remote", "add", "fork", "git@github.com:me/app.git"],
        )
        .unwrap();
        assert!(select_remote(&work, &sample_pr()).is_err());

        run_git(
            &work,
            &[
                "remote",
                "add",
                "upstream",
                "https://github.com/Acme/app.git",
            ],
        )
        .unwrap();
        assert_eq!(select_remote(&work, &sample_pr()).unwrap(), "upstream");

        // `origin` wins when it also matches.
        run_git(
            &work,
            &["remote", "set-url", "origin", "git@github.com:acme/app.git"],
        )
        .unwrap();
        assert_eq!(select_remote(&work, &sample_pr()).unwrap(), "origin");
    }

    #[cfg(unix)]
    #[test]
    fn publish_replaces_a_symlink_at_the_destination() {
        let dir = TempDirGuard::create("belt-pr-symlink-test").unwrap();
        let (bare, work) = git_fixture(&dir);

        let outside = dir.path().join("outside.txt");
        fs::write(&outside, b"keep me").unwrap();

        // Seed `pr-assets` on origin with a symlink named like the upload.
        let seed = dir.path().join("seed");
        fs::create_dir_all(&seed).unwrap();
        run_git(&seed, &["init"]).unwrap();
        run_git(&seed, &["config", "user.name", "Test User"]).unwrap();
        run_git(&seed, &["config", "user.email", "test@example.com"]).unwrap();
        run_git(&seed, &["config", "commit.gpgsign", "false"]).unwrap();
        std::os::unix::fs::symlink(&outside, seed.join("pr-1-shot.png")).unwrap();
        run_git(&seed, &["add", "pr-1-shot.png"]).unwrap();
        run_git(&seed, &["commit", "-m", "seed"]).unwrap();
        run_git(
            &seed,
            &["push", bare.to_str().unwrap(), "HEAD:refs/heads/pr-assets"],
        )
        .unwrap();

        let asset = dir.path().join("shot.png");
        fs::write(&asset, b"png").unwrap();
        publish_to_branch(&work, "origin", "pr-assets", &asset, "pr-1-shot.png", 1).unwrap();

        assert_eq!(fs::read(&outside).unwrap(), b"keep me");
        let blob = run_git(
            &bare,
            &["cat-file", "-p", "refs/heads/pr-assets:pr-1-shot.png"],
        )
        .unwrap();
        assert_eq!(blob, "png");
    }
}
