//! CLI argument parsing for `pr`.

use std::path::PathBuf;

use local_common::{split_flag, ArgCursor, CommonFlags};

pub const DEFAULT_SECTION: &str = "Media";
pub const DEFAULT_BRANCH: &str = "pr-assets";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttachOpts {
    pub file: PathBuf,
    pub section: String,
    pub branch: String,
    pub comment: bool,
    pub mp4_to_gif: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    View,
    Web,
    Attach(AttachOpts),
    Help,
    Version,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parsed {
    pub action: Action,
    pub target: Option<String>,
    pub repo: Option<String>,
    pub compact: bool,
    pub hud: bool,
    pub all_files: bool,
    pub full_body: bool,
    pub all_checks: bool,
    pub raw_json: bool,
    pub flags: CommonFlags,
}

impl Default for Parsed {
    fn default() -> Self {
        Self {
            action: Action::View,
            target: None,
            repo: None,
            compact: false,
            hud: false,
            all_files: false,
            full_body: false,
            all_checks: false,
            raw_json: false,
            flags: CommonFlags::default(),
        }
    }
}

pub const VERSION: &str = concat!("belt-pr ", env!("CARGO_PKG_VERSION"));

pub const HELP: &str = r#"belt-pr [TARGET] [OPTIONS] — terminal-friendly GitHub pull request overview.

Infers the pull request from the current git branch when TARGET is omitted.
Also available via `belt pr`.

USAGE
    belt-pr                              # PR for current git branch
    belt-pr 142                          # PR #142 in current repo
    belt-pr #142                         # same, leading '#' stripped
    belt-pr feat/auth                    # PR for branch feat/auth
    belt-pr https://github.com/o/r/pull/1
    belt-pr 142 -R owner/repo            # PR in another repository
    belt-pr view attach                  # PR for a branch named `attach` or `view`
    belt-pr -c                           # compact one-screen summary
    belt-pr --checks --files             # expand all checks and changed files
    belt-pr attach demo.png              # upload media and embed in PR body
    belt-pr attach 142 demo.mp4 --mp4-to-gif --comment

SUBCOMMANDS
    attach [TARGET] <FILE>    upload screenshot/GIF/video to a branch and embed in PR
                              (-R requires TARGET; images embed inline, video as a link
                              unless --mp4-to-gif)
    view [TARGET]             explicit view form; frees the branch name `attach`

OPTIONS
    -R, --repo <OWNER/REPO>   select repository ([HOST/]OWNER/REPO)
    -c, --compact             compact view (omit commits, files, body)
        --hud                 merge-readiness HUD card (checks, review threads, approvals)
    -f, --files               show all changed files (default: top 10)
    -b, --body                show full PR description (default: 10-line preview)
        --checks              show all status checks
    -w, --web                 open the pull request in the browser
    -j, --json                print raw JSON from `gh pr view`
        --color               force colour output
        --no-color            disable colour output
    -h, --help                print this help
    -V, --version             print version

ATTACH OPTIONS
        --section <TITLE>     PR body heading to update (default: Media)
        --branch <NAME>       branch used to host uploaded assets (default: pr-assets)
        --comment             post embed as a PR comment instead of editing PR body
        --mp4-to-gif          transcode video (.mp4/.mov/.webm) to GIF via ffmpeg
"#;

/// Boolean flags: `--hud=false` must be an error, not a silent `--hud`.
const SWITCHES: &[&str] = &[
    "-h",
    "--help",
    "-V",
    "--version",
    "-w",
    "--web",
    "-c",
    "--compact",
    "--hud",
    "-f",
    "--files",
    "-b",
    "--body",
    "--checks",
    "-j",
    "--json",
    "--comment",
    "--mp4-to-gif",
];

fn normalize_target(s: &str) -> Result<String, String> {
    match s.strip_prefix('#') {
        Some("") => Err("invalid PR target: `#`".to_string()),
        Some(rest) if rest.chars().all(|c| c.is_ascii_digit()) => Ok(rest.to_string()),
        _ => Ok(s.to_string()),
    }
}

pub fn parse<I: IntoIterator<Item = String>>(args: I) -> Result<Parsed, String> {
    let mut cursor = ArgCursor::new(args.into_iter());
    let mut p = Parsed::default();
    let mut is_attach = false;
    let mut is_view = false;
    let mut attach_positionals: Vec<String> = Vec::new();
    let mut section = DEFAULT_SECTION.to_string();
    let mut branch = DEFAULT_BRANCH.to_string();
    let mut comment = false;
    let mut mp4_to_gif = false;

    while let Some(a) = cursor.next() {
        let (flag, inline) = split_flag(&a);
        if inline.is_some() && SWITCHES.contains(&flag) {
            return Err(format!("{flag} does not take a value"));
        }
        match flag {
            "-h" | "--help" => p.action = Action::Help,
            "-V" | "--version" => p.action = Action::Version,
            "-w" | "--web" => {
                if is_attach {
                    return Err(format!("{flag} is not valid with `attach`"));
                }
                p.action = Action::Web;
            }
            "-c" | "--compact" => {
                if is_attach {
                    return Err(format!("{flag} is not valid with `attach`"));
                }
                p.compact = true;
            }
            "--hud" => {
                if is_attach {
                    return Err("--hud is not valid with `attach`".to_string());
                }
                p.hud = true;
            }
            "-f" | "--files" => {
                if is_attach {
                    return Err(format!("{flag} is not valid with `attach`"));
                }
                p.all_files = true;
            }
            "-b" | "--body" => {
                if is_attach {
                    return Err(format!("{flag} is not valid with `attach`"));
                }
                p.full_body = true;
            }
            "--checks" => {
                if is_attach {
                    return Err("--checks is not valid with `attach`".to_string());
                }
                p.all_checks = true;
            }
            "-j" | "--json" => {
                if is_attach {
                    return Err(format!("{flag} is not valid with `attach`"));
                }
                p.raw_json = true;
            }
            "--section" => {
                if !is_attach {
                    return Err("--section is only valid with `attach`".to_string());
                }
                let val = cursor.require_value("--section", inline)?;
                if val.trim().is_empty() {
                    return Err("--section cannot be empty".to_string());
                }
                if val.contains(['\n', '\r']) {
                    return Err("--section must be a single line".to_string());
                }
                section = val;
            }
            "--branch" => {
                if !is_attach {
                    return Err("--branch is only valid with `attach`".to_string());
                }
                let val = cursor.require_value("--branch", inline)?;
                if val.trim().is_empty() {
                    return Err("--branch cannot be empty".to_string());
                }
                branch = val;
            }
            "--comment" => {
                if !is_attach {
                    return Err("--comment is only valid with `attach`".to_string());
                }
                comment = true;
            }
            "--mp4-to-gif" => {
                if !is_attach {
                    return Err("--mp4-to-gif is only valid with `attach`".to_string());
                }
                mp4_to_gif = true;
            }
            f if p.flags.check_arg(f) => {}
            "-R" | "--repo" => {
                p.repo = Some(cursor.require_value("--repo", inline)?);
            }
            s if s.starts_with('-') => return Err(format!("unknown flag: {s}")),
            s => {
                if !is_attach && !is_view && p.target.is_none() && s == "view" {
                    is_view = true;
                    continue;
                }
                if !is_attach && !is_view && p.target.is_none() && s == "attach" {
                    if p.compact
                        || p.hud
                        || p.all_files
                        || p.full_body
                        || p.all_checks
                        || p.raw_json
                        || matches!(p.action, Action::Web)
                    {
                        return Err("view flags are not valid with `attach`".to_string());
                    }
                    is_attach = true;
                    continue;
                }
                if is_attach {
                    if attach_positionals.len() >= 2 {
                        return Err(format!("unexpected argument: {s}"));
                    }
                    attach_positionals.push(s.to_string());
                } else {
                    if p.target.is_some() {
                        return Err(format!("unexpected argument: {s}"));
                    }
                    p.target = Some(normalize_target(s)?);
                }
            }
        }
    }

    if is_attach && !matches!(p.action, Action::Help | Action::Version) {
        let file = match attach_positionals.len() {
            0 => return Err("missing <FILE> argument for `attach`".to_string()),
            1 => PathBuf::from(attach_positionals.remove(0)),
            2 => {
                let target = attach_positionals.remove(0);
                p.target = Some(normalize_target(&target)?);
                PathBuf::from(attach_positionals.remove(0))
            }
            _ => unreachable!(),
        };
        if p.repo.is_some() && p.target.is_none() {
            return Err(
                "`attach` with --repo requires a TARGET (PR number, branch or URL)".to_string(),
            );
        }
        p.action = Action::Attach(AttachOpts {
            file,
            section,
            branch,
            comment,
            mp4_to_gif,
        });
    }

    Ok(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(s: &[&str]) -> Vec<String> {
        s.iter().map(|x| (*x).to_string()).collect()
    }

    #[test]
    fn defaults_to_cwd_view() {
        let p = parse(args(&[])).unwrap();
        assert_eq!(p.action, Action::View);
        assert_eq!(p.target, None);
        assert_eq!(p.repo, None);
    }

    #[test]
    fn strips_hash_from_pr_number() {
        let p = parse(args(&["#142"])).unwrap();
        assert_eq!(p.target.as_deref(), Some("142"));
    }

    #[test]
    fn preserves_hash_in_branch_name() {
        let p = parse(args(&["#topic"])).unwrap();
        assert_eq!(p.target.as_deref(), Some("#topic"));
    }

    #[test]
    fn parses_repo_and_flags() {
        let p = parse(args(&[
            "99",
            "-R",
            "acme/app",
            "--compact",
            "--checks",
            "--no-color",
        ]))
        .unwrap();
        assert_eq!(p.target.as_deref(), Some("99"));
        assert_eq!(p.repo.as_deref(), Some("acme/app"));
        assert!(p.compact);
        assert!(p.all_checks);
        assert!(p.flags.no_color);
    }

    #[test]
    fn rejects_values_on_switches() {
        assert!(parse(args(&["--hud=false"])).is_err());
        assert!(parse(args(&["--compact=0"])).is_err());
        assert!(parse(args(&["--hud"])).unwrap().hud);
    }

    #[test]
    fn rejects_unknown_flag_and_extra_positional() {
        assert!(parse(args(&["--bogus"])).is_err());
        assert!(parse(args(&["1", "2"])).is_err());
        assert!(parse(args(&["#"])).is_err());
    }

    #[test]
    fn attach_single_positional_infers_pr_and_defaults() {
        let p = parse(args(&["attach", "shot.png"])).unwrap();
        assert_eq!(p.target, None);
        assert_eq!(p.repo, None);
        assert_eq!(
            p.action,
            Action::Attach(AttachOpts {
                file: PathBuf::from("shot.png"),
                section: "Media".to_string(),
                branch: "pr-assets".to_string(),
                comment: false,
                mp4_to_gif: false,
            })
        );
    }

    #[test]
    fn attach_two_positionals_sets_target_and_file() {
        let p = parse(args(&["attach", "#142", "path/to/demo.mp4"])).unwrap();
        assert_eq!(p.target.as_deref(), Some("142"));
        assert_eq!(
            p.action,
            Action::Attach(AttachOpts {
                file: PathBuf::from("path/to/demo.mp4"),
                section: "Media".to_string(),
                branch: "pr-assets".to_string(),
                comment: false,
                mp4_to_gif: false,
            })
        );

        let url = parse(args(&[
            "attach",
            "https://github.com/o/r/pull/9",
            "clip.gif",
        ]))
        .unwrap();
        assert_eq!(url.target.as_deref(), Some("https://github.com/o/r/pull/9"));
    }

    #[test]
    fn attach_parses_all_flags() {
        let p = parse(args(&[
            "attach",
            "42",
            "recording.mp4",
            "-R",
            "acme/app",
            "--section",
            "Demo Video",
            "--branch=custom-assets",
            "--comment",
            "--mp4-to-gif",
            "--no-color",
        ]))
        .unwrap();
        assert_eq!(p.target.as_deref(), Some("42"));
        assert_eq!(p.repo.as_deref(), Some("acme/app"));
        assert!(p.flags.no_color);
        assert_eq!(
            p.action,
            Action::Attach(AttachOpts {
                file: PathBuf::from("recording.mp4"),
                section: "Demo Video".to_string(),
                branch: "custom-assets".to_string(),
                comment: true,
                mp4_to_gif: true,
            })
        );
    }

    #[test]
    fn attach_help_does_not_require_file() {
        let p = parse(args(&["attach", "--help"])).unwrap();
        assert_eq!(p.action, Action::Help);
    }

    #[test]
    fn attach_rejects_invalid_invocations() {
        assert!(parse(args(&["attach"])).is_err());
        assert!(parse(args(&["attach", "1", "a.png", "b.png"])).is_err());
        assert!(parse(args(&["attach", "#", "a.png"])).is_err());
        assert!(parse(args(&["attach", "a.png", "--comment=true"])).is_err());
        assert!(parse(args(&["attach", "a.png", "--mp4-to-gif=1"])).is_err());
        assert!(parse(args(&["attach", "a.png", "--section", ""])).is_err());
        assert!(parse(args(&["attach", "a.png", "--branch", "   "])).is_err());
        assert!(parse(args(&["attach", "a.png", "--hud"])).is_err());
        assert!(parse(args(&["--hud", "attach", "a.png"])).is_err());
        assert!(parse(args(&["--comment"])).is_err());
        assert!(parse(args(&["--mp4-to-gif"])).is_err());
        assert!(parse(args(&["attach", "a.png", "--section", "a\nb"])).is_err());
        assert!(parse(args(&["attach", "a.png", "-R", "acme/app"])).is_err());
    }

    #[test]
    fn view_subcommand_frees_attach_branch_name() {
        let p = parse(args(&["view", "attach"])).unwrap();
        assert_eq!(p.action, Action::View);
        assert_eq!(p.target.as_deref(), Some("attach"));

        let w = parse(args(&["view", "attach", "--web"])).unwrap();
        assert_eq!(w.action, Action::Web);
        assert_eq!(w.target.as_deref(), Some("attach"));

        assert_eq!(parse(args(&["view"])).unwrap().target, None);
    }
}
