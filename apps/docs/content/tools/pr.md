+++
title = "pr"
description = "Terminal GitHub PR overview and media uploader."
weight = 6

[extra]
icon = "icons/pr.svg"
install = "brew install alanrsoares/tap/belt-pr"
example = "belt pr --hud · belt pr attach demo.png"
+++

`pr` shows a visually rich GitHub pull request overview in the terminal. It
infers the PR from the current git branch when no `TARGET` is given, and can
upload media (screenshots, GIFs, video) directly into the PR body.

## Usage

```text
belt-pr [TARGET] [OPTIONS]
```

Also available as `belt pr`.

### Examples

```sh
belt pr                              # PR for current git branch
belt pr 142                          # PR #142 in current repo
belt pr feat/auth                    # PR for branch feat/auth
belt pr https://github.com/o/r/pull/1
belt pr 142 -R owner/repo            # PR in another repository
belt pr -c                           # compact one-screen summary
belt pr --checks --files             # expand all checks and changed files
belt pr attach demo.png              # upload media and embed in PR body
belt pr attach 142 demo.mp4 --mp4-to-gif --comment
```

## Sample output

```text
$ belt pr 50 --hud
#50  feat(docs): add docs site                             OPEN
     main ← docs/zola-site   +412 -18   12 files

CHECKS   ✓ ci / rust (1m 12s)   ✓ ci / docs (14s)
REVIEWS  ✓ 1 approval   0 unresolved threads
MERGE    Ready to merge (MERGEABLE)
```

## Options

| Flag                      | Meaning                                                      |
| :------------------------ | :----------------------------------------------------------- |
| `-R, --repo <OWNER/REPO>` | Select repository (`[HOST/]OWNER/REPO`).                     |
| `-c, --compact`           | Compact view (omit commits, files, body).                    |
| `--hud`                   | Merge-readiness HUD card (checks, review threads, approvals).|
| `-f, --files`             | Show all changed files (default: top 10).                    |
| `-b, --body`              | Show full PR description (default: 10-line preview).         |
| `--checks`                | Show all status checks.                                      |
| `-w, --web`               | Open the pull request in the browser.                        |
| `-j, --json`              | Print raw JSON from `gh pr view`.                            |
| `--color`                 | Force colour output.                                         |
| `--no-color`              | Disable colour output.                                       |
| `-h, --help`              | Print help.                                                  |
| `-V, --version`           | Print version.                                               |

## `belt pr attach`

Requires Git ≥ 2.42 (`git worktree add --orphan`) and `gh`. Uploads media to
a dedicated branch (default `pr-assets`, refusing to touch branches with
non-`pr-<n>-*` files or overwrite mismatched bytes) and embeds it in the PR
body. Use `--comment` to avoid concurrent body edits; `--mp4-to-gif` converts
video via `ffmpeg`. `-R` requires an explicit `TARGET`.

See the [attaching PR media guide](@/guides/pr-media-attach.md) for a full
recording-to-PR workflow with `belt webdriver` and `belt pr attach`.

### Attach options

| Flag                | Meaning                                        |
| :------------------ | :--------------------------------------------- |
| `--section <TITLE>` | PR body heading to update (default: `Media`).  |
| `--branch <NAME>`   | Branch to store media on (default: `pr-assets`).|
| `--comment`         | Post a comment instead of editing the PR body. |
| `--mp4-to-gif`      | Convert MP4 video to GIF via `ffmpeg`.         |
