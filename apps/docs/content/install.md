+++
title = "Install"
description = "Install belt and its tools via Homebrew, the shell installer, PowerShell, or cargo."
+++

Prebuilt binaries ship for macOS (`arm64`/`x64`), Linux (`x64`/`arm64`), and
Windows (`x64`). Each tool is released independently
(e.g. `webdriver-v0.8.1`), so you can install or pin a single tool if you want.

## Homebrew (macOS & Linux)

```sh
# trust the tap (required on Homebrew 7+) and install belt + all tools
brew trust alanrsoares/tap
brew install alanrsoares/tap/belt

# or a single tool
brew install alanrsoares/tap/belt-jwt
```

## macOS & Linux (shell installer)

```sh
# install all tools into ~/.local/bin
curl -fsSL https://raw.githubusercontent.com/alanrsoares/belt/main/install.sh | sh

# or specific tools only (accepts crate or belt-* binary names)
curl -fsSL https://raw.githubusercontent.com/alanrsoares/belt/main/install.sh | sh -s -- belt webdriver jwt
```

## Windows (PowerShell)

```powershell
# install all tools into ~\.local\bin
irm https://raw.githubusercontent.com/alanrsoares/belt/main/install.ps1 | iex

# or specific tools only (accepts crate or belt-* binary names)
& ([scriptblock]::Create((irm https://raw.githubusercontent.com/alanrsoares/belt/main/install.ps1))) belt webdriver jwt
```

## From source

Not published on crates.io — most names are taken.

```sh
cargo install --git https://github.com/alanrsoares/belt webdriver
just install-all   # from a local clone
```

## Environment variables

| Variable       | Purpose                                                       |
| :------------- | :------------------------------------------------------------ |
| `BELT_BIN_DIR` | Install directory (defaults to `~/.local/bin`).               |
| `BELT_VERSION` | Pin a specific tag, e.g. `webdriver-v0.8.1`.                  |
| `GITHUB_TOKEN` | Avoid anonymous GitHub API rate limits during install/update. |

## Agent skills

```sh
npx skills add alanrsoares/belt -s webdriver
```
