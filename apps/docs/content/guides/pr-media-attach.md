+++
title = "Attaching demos to GitHub PRs"
description = "Capture screenshots or recordings with webdriver and embed them cleanly with belt pr attach."
weight = 3
+++

Reviewing UI changes is much faster when the pull request includes a
screenshot or short demo clip. Combine `belt webdriver` with `belt pr attach`
to capture and embed media from the terminal without dragging files into the
GitHub web UI.

## 1. Capture a screenshot or recording

```sh
# Full-page screenshot of a local dev server
belt webdriver http://localhost:3000 settle screenshot --full-page preview.png

# Or drive a short flow and save the result
belt webdriver --session app http://localhost:3000 \
  click 'role=button:New item' \
  fill 'role=textbox:Title' 'Ship Zola docs' \
  press Enter \
  settle \
  screenshot created.png
```

## 2. Attach to the current branch's PR

`belt pr attach` infers the PR from your current git branch, commits the file
to a dedicated orphan branch (`pr-assets` by default), and inserts a Markdown
image link under `## Media` in the PR body:

```sh
belt pr attach created.png
```

To convert an `.mp4` screen recording into an inline GIF (requires `ffmpeg` on
`PATH`) and post it as a PR comment (avoiding concurrent edits to the PR body):

```sh
belt pr attach demo.mp4 --mp4-to-gif --comment
```

## 3. Check merge readiness from the terminal

```sh
belt pr --hud
```

Safety guarantees built into `belt pr attach`:
- Requires Git ≥ 2.42 (`git worktree add --orphan`) and an authenticated `gh` CLI (plus `ffmpeg` on `PATH` when using `--mp4-to-gif`).
- Refuses to touch target branches that contain non-`pr-<n>-*` files.
- Refuses to overwrite an existing regular file at the target path with different bytes (symlinks at that path are replaced).
