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

pub const SUPPORTED_EXTENSIONS: &[&str] =
    &["png", "jpg", "jpeg", "webp", "gif", "mp4", "mov", "webm"];

pub const VIDEO_EXTENSIONS: &[&str] = &["mp4", "mov", "webm"];

const FFMPEG_FILTER: &str = "fps=8,scale=1080:-1:flags=lanczos";

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn unique_temp_path(prefix: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("{prefix}-{}-{nanos}-{seq}", std::process::id()))
}

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn create(prefix: &str) -> Result<Self, String> {
        let path = unique_temp_path(prefix);
        fs::create_dir_all(&path)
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

struct WorktreeGuard {
    repo_root: PathBuf,
    worktree_dir: PathBuf,
    temp_branch: Option<String>,
    created: bool,
}

impl WorktreeGuard {
    fn new(repo_root: PathBuf, worktree_dir: PathBuf) -> Self {
        Self {
            repo_root,
            worktree_dir,
            temp_branch: None,
            created: false,
        }
    }
}

impl Drop for WorktreeGuard {
    fn drop(&mut self) {
        if self.created {
            let _ = Command::new("git")
                .arg("-C")
                .arg(&self.repo_root)
                .args(["worktree", "remove", "--force"])
                .arg(&self.worktree_dir)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
        if self.worktree_dir.exists() {
            let _ = fs::remove_dir_all(&self.worktree_dir);
        }
        if let Some(ref branch) = self.temp_branch {
            let _ = Command::new("git")
                .arg("-C")
                .arg(&self.repo_root)
                .args(["branch", "-D", branch])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
        let _ = Command::new("git")
            .arg("-C")
            .arg(&self.repo_root)
            .args(["worktree", "prune"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

/// Validate that `path` exists as a regular file and has a supported media extension.
/// Returns the lowercased extension without the leading dot.
pub fn validate_media_path(path: &Path, mp4_to_gif: bool) -> Result<String, String> {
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
pub fn sanitize_stem(raw: &str) -> String {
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

/// Build the published asset filename: `pr-<number>-<sanitized-stem>.<ext>`.
pub fn asset_filename(pr_number: u64, source: &Path, ext: &str) -> String {
    let stem = source
        .file_stem()
        .and_then(|s| s.to_str())
        .map(sanitize_stem)
        .unwrap_or_else(|| "media".to_string());
    let ext = ext.to_ascii_lowercase();
    format!("pr-{pr_number}-{stem}.{ext}")
}

/// Build a safe markdown alt text from the source file stem.
pub fn alt_text(source: &Path, fallback: &str) -> String {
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

/// Build the raw GitHub blob URL for an uploaded asset.
pub fn asset_url(pr: &PrRef, branch: &str, filename: &str) -> String {
    format!(
        "https://{}/{}/{}/blob/{branch}/{filename}?raw=true",
        pr.host, pr.owner, pr.repo
    )
}

/// Build the markdown image embed for an uploaded asset.
pub fn markdown_embed(alt: &str, url: &str) -> String {
    format!("![{alt}]({url})")
}

fn extract_embed_url(embed: &str) -> Option<&str> {
    let start = embed.find("](")?;
    let rest = &embed[start + 2..];
    let end = rest.rfind(')')?;
    Some(&rest[..end])
}

fn is_fence_delimiter(trimmed: &str) -> Option<char> {
    if trimmed.starts_with("```") {
        Some('`')
    } else if trimmed.starts_with("~~~") {
        Some('~')
    } else {
        None
    }
}

fn is_level1_or_2_heading(trimmed: &str) -> bool {
    trimmed.starts_with("# ") || trimmed.starts_with("## ")
}

/// Splice `embed` into the `## <section>` block of a PR markdown body.
///
/// - Creates `## <section>` at the end of the body if it does not exist.
/// - If `## <section>` already exists, updates any line referencing the same URL
///   in place (idempotent re-attach) or appends `embed` inside that section while
///   preserving surrounding sections.
/// - Ignores headings inside fenced code blocks.
pub fn splice_markdown_section(body: &str, section: &str, embed: &str) -> String {
    let normalized = body.replace("\r\n", "\n");
    let target_heading = format!("## {}", section.trim());

    if normalized.trim().is_empty() {
        return format!("{target_heading}\n\n{embed}\n");
    }

    let lines: Vec<&str> = normalized.lines().collect();
    let mut fence: Option<char> = None;
    let mut section_start: Option<usize> = None;

    for (idx, line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        if let Some(delim) = is_fence_delimiter(trimmed) {
            match fence {
                Some(open) if open == delim => fence = None,
                None => fence = Some(delim),
                _ => {}
            }
            continue;
        }
        if fence.is_none() && trimmed == target_heading {
            section_start = Some(idx);
            break;
        }
    }

    let Some(start) = section_start else {
        let trimmed_body = normalized.trim_end();
        return format!("{trimmed_body}\n\n{target_heading}\n\n{embed}\n");
    };

    let mut end = lines.len();
    fence = None;
    for (idx, line) in lines.iter().enumerate().skip(start + 1) {
        let trimmed = line.trim();
        if let Some(delim) = is_fence_delimiter(trimmed) {
            match fence {
                Some(open) if open == delim => fence = None,
                None => fence = Some(delim),
                _ => {}
            }
            continue;
        }
        if fence.is_none() && is_level1_or_2_heading(trimmed) {
            end = idx;
            break;
        }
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
    for line in &mut section_lines {
        if line.trim() == embed
            || url_needle
                .as_deref()
                .is_some_and(|needle| line.contains(needle))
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
    out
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
    Ok(PathBuf::from(root.trim()))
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
pub fn transcode_to_gif(input: &Path, work_dir: &Path) -> Result<PathBuf, String> {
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

/// Publish `src_file` to `origin/<branch>` as `dest_filename` using a temporary
/// `git worktree` that is always cleaned up on drop.
///
/// Returns `Ok(true)` if a new commit was pushed, or `Ok(false)` if the exact
/// file contents were already present on `origin/<branch>`.
pub fn publish_to_branch(
    repo_root: &Path,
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
    let remote_check = run_git(repo_root, &["ls-remote", "--heads", "origin", &remote_ref])?;

    if !remote_check.trim().is_empty() {
        run_git(repo_root, &["fetch", "origin", branch])?;
        run_git(
            repo_root,
            &["worktree", "add", "--detach", &wt_str, "FETCH_HEAD"],
        )?;
        guard.created = true;
    } else {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let temp_branch = format!("belt-pr-attach-{}-{nanos}-{seq}", std::process::id());
        run_git(
            repo_root,
            &["worktree", "add", "--orphan", "-b", &temp_branch, &wt_str],
        )?;
        guard.created = true;
        guard.temp_branch = Some(temp_branch);
    }

    let dest_path = wt_dir.join(dest_filename);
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

    let push_spec = format!("HEAD:refs/heads/{branch}");
    run_git(&wt_dir, &["push", "origin", &push_spec])?;

    Ok(true)
}

/// Execute `belt-pr attach`.
pub fn run_attach(
    target: Option<&str>,
    repo: Option<&str>,
    opts: &AttachOpts,
    c: &Colour,
    out: &mut impl Write,
) -> Result<(), String> {
    let source_ext = validate_media_path(&opts.file, opts.mp4_to_gif)?;
    let repo_root = find_repo_root()?;
    let pr = gh::fetch_pr_ref(target, repo)?;

    let _transcode_dir;
    let (upload_path, output_ext) = if opts.mp4_to_gif {
        let dir = TempDirGuard::create("belt-pr-attach-gif")?;
        let gif = transcode_to_gif(&opts.file, dir.path())?;
        _transcode_dir = Some(dir);
        (gif, "gif".to_string())
    } else {
        _transcode_dir = None;
        (opts.file.clone(), source_ext)
    };

    let filename = asset_filename(pr.number, &opts.file, &output_ext);
    let alt = alt_text(&opts.file, &filename);
    let url = asset_url(&pr, &opts.branch, &filename);
    let embed = markdown_embed(&alt, &url);

    let pushed = publish_to_branch(&repo_root, &opts.branch, &upload_path, &filename, pr.number)?;

    if opts.comment {
        gh::post_pr_comment(target, repo, &embed)?;
    } else {
        let current_body = gh::fetch_pr_body(target, repo)?;
        let updated_body = splice_markdown_section(&current_body, &opts.section, &embed);
        gh::edit_pr_body(target, repo, &updated_body)?;
    }

    let status_note = if pushed { "uploaded" } else { "unchanged" };
    let target_desc = if opts.comment {
        format!("commented on PR #{}", pr.number)
    } else {
        format!("updated ## {} in PR #{}", opts.section, pr.number)
    };
    writeln!(out, "{} {filename} ({status_note}) → {url}", c.green("✓"))
        .map_err(|e| format!("failed to write output: {e}"))?;
    writeln!(out, "  {target_desc}").map_err(|e| format!("failed to write output: {e}"))?;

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
    fn builds_asset_filename_and_url_and_embed() {
        let pr = sample_pr();
        let name = asset_filename(pr.number, Path::new("/tmp/My Demo (2).PNG"), "png");
        assert_eq!(name, "pr-42-my-demo-2.png");

        let url = asset_url(&pr, "pr-assets", &name);
        assert_eq!(
            url,
            "https://github.com/acme/app/blob/pr-assets/pr-42-my-demo-2.png?raw=true"
        );

        let alt = alt_text(Path::new("/tmp/My [Demo]\n(2).PNG"), &name);
        assert_eq!(alt, "My Demo (2)");
        assert_eq!(
            markdown_embed(&alt, &url),
            "![My Demo (2)](https://github.com/acme/app/blob/pr-assets/pr-42-my-demo-2.png?raw=true)"
        );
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

    #[test]
    fn splice_into_empty_body() {
        let embed = "![demo](https://github.com/o/r/blob/pr-assets/pr-1-demo.png?raw=true)";
        assert_eq!(
            splice_markdown_section("", "Media", embed),
            format!("## Media\n\n{embed}\n")
        );
        assert_eq!(
            splice_markdown_section("   \n\n  ", "Media", embed),
            format!("## Media\n\n{embed}\n")
        );
    }

    #[test]
    fn splice_appends_new_section_when_missing() {
        let body = "## Summary\n\nFixes login flow.\n\n";
        let embed = "![demo](https://github.com/o/r/blob/pr-assets/pr-1-demo.png?raw=true)";
        assert_eq!(
            splice_markdown_section(body, "Media", embed),
            format!("## Summary\n\nFixes login flow.\n\n## Media\n\n{embed}\n")
        );
    }

    #[test]
    fn splice_populates_empty_existing_section_preserving_following_sections() {
        let body = "## Summary\n\nHi\n\n## Media\n\n## Testing\n\ncargo test\n";
        let embed = "![demo](https://github.com/o/r/blob/pr-assets/pr-1-demo.png?raw=true)";
        assert_eq!(
            splice_markdown_section(body, "Media", embed),
            format!("## Summary\n\nHi\n\n## Media\n\n{embed}\n\n## Testing\n\ncargo test\n")
        );
    }

    #[test]
    fn splice_appends_second_asset_and_replaces_same_url_idempotently() {
        let embed1 = "![one](https://github.com/o/r/blob/pr-assets/pr-1-one.png?raw=true)";
        let embed2 = "![two](https://github.com/o/r/blob/pr-assets/pr-1-two.png?raw=true)";
        let body = format!("## Summary\n\nHi\n\n## Media\n\n{embed1}\n\n## Notes\n\nDone\n");

        let with_two = splice_markdown_section(&body, "Media", embed2);
        assert_eq!(
            with_two,
            format!("## Summary\n\nHi\n\n## Media\n\n{embed1}\n{embed2}\n\n## Notes\n\nDone\n")
        );

        let updated1 =
            "![one updated](https://github.com/o/r/blob/pr-assets/pr-1-one.png?raw=true)";
        let replaced = splice_markdown_section(&with_two, "Media", updated1);
        assert_eq!(
            replaced,
            format!("## Summary\n\nHi\n\n## Media\n\n{updated1}\n{embed2}\n\n## Notes\n\nDone\n")
        );
    }

    #[test]
    fn splice_ignores_headings_inside_fenced_code_blocks() {
        let body = "Example:\n```markdown\n## Media\n```\n";
        let embed = "![demo](https://github.com/o/r/blob/pr-assets/pr-1-demo.png?raw=true)";
        assert_eq!(
            splice_markdown_section(body, "Media", embed),
            format!("Example:\n```markdown\n## Media\n```\n\n## Media\n\n{embed}\n")
        );
    }

    #[test]
    fn splice_handles_crlf_and_subheadings_inside_section() {
        let body = "## Media\r\n\r\n### Before\r\n\r\n![old](u0)\r\n\r\n## Next\r\n\r\nTail\r\n";
        let embed = "![new](u1)";
        assert_eq!(
            splice_markdown_section(body, "Media", embed),
            "## Media\n\n### Before\n\n![old](u0)\n![new](u1)\n\n## Next\n\nTail\n"
        );
    }

    #[test]
    fn publish_to_branch_creates_orphan_then_updates_and_cleans_up_worktrees() {
        let dir = TempDirGuard::create("belt-pr-git-test").unwrap();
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

        let asset1 = dir.path().join("shot1.png");
        fs::write(&asset1, b"png-bytes-1").unwrap();

        // First publish: creates orphan `pr-assets` on origin.
        let pushed1 = publish_to_branch(&work, "pr-assets", &asset1, "pr-7-shot1.png", 7).unwrap();
        assert!(pushed1);

        // Re-publishing identical bytes is a clean no-op.
        let pushed_dup =
            publish_to_branch(&work, "pr-assets", &asset1, "pr-7-shot1.png", 7).unwrap();
        assert!(!pushed_dup);

        // Second publish: updates existing `pr-assets` branch on origin.
        let asset2 = dir.path().join("shot2.png");
        fs::write(&asset2, b"png-bytes-2").unwrap();
        let pushed2 = publish_to_branch(&work, "pr-assets", &asset2, "pr-7-shot2.png", 7).unwrap();
        assert!(pushed2);

        // Both files exist on origin's pr-assets branch.
        let tree = run_git(&bare, &["ls-tree", "--name-only", "refs/heads/pr-assets"]).unwrap();
        let names: Vec<&str> = tree.lines().collect();
        assert_eq!(names, vec!["pr-7-shot1.png", "pr-7-shot2.png"]);

        // No leftover worktrees or temp local branches in the working repo.
        let wt_list = run_git(&work, &["worktree", "list", "--porcelain"]).unwrap();
        assert_eq!(wt_list.matches("worktree ").count(), 1);
        let branches = run_git(&work, &["branch", "--list", "belt-pr-attach-*"]).unwrap();
        assert!(branches.trim().is_empty());
    }
}
