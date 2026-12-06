//! Consistent locations for per-tool data on this machine.
//!
//! Resolution order (first match wins):
//!    1. `XDG_DATA_HOME` when set.
//!    2. A conventional fallback rooted at the user's home directory.
//!
//! On macOS the fallback is XDG-style (`~/.local/share/...`) rather than
//! `~/Library/...`, matching how the rest of this machine's dotfiles are laid
//! out (`~/.config/zsh`, `~/.config/starship`, `~/.config/mise`, …). On Linux
//! this is already the native convention. Each tool then gets a predictable
//! `~/.local/share/belt/<tool>/` home.

use std::env;
use std::path::{Path, PathBuf};

/// Parent directory holding one subdirectory per tool:
/// `~/.local/share/belt/<tool>`.
pub const TOOL_ROOT: &str = "belt";

/// Resolve the user's home directory from `$HOME` (or `%USERPROFILE%` on Windows).
pub fn home_dir() -> Option<PathBuf> {
    env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .or_else(|| env::var_os("USERPROFILE").filter(|v| !v.is_empty()))
        .map(PathBuf::from)
}

/// XDG data dir for `tool`, e.g. `~/.local/share/belt/<tool>`.
pub fn tool_data_dir(tool: &str) -> Option<PathBuf> {
    if let Some(base) = env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(base).join(TOOL_ROOT).join(tool));
    }
    home_dir().map(|h| join_under(&h, ".local/share", tool))
}

/// Pure join helper, kept separate from the env lookups above so the path
/// layout is unit-testable without mutating process-global environment.
pub(crate) fn join_under(root: &Path, subdir: &str, tool: &str) -> PathBuf {
    root.join(subdir).join(TOOL_ROOT).join(tool)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn join_under_composes_the_documented_layout() {
        let root = PathBuf::from("/Users/test");
        assert_eq!(
            join_under(&root, ".local/share", "webdriver"),
            PathBuf::from("/Users/test/.local/share/belt/webdriver")
        );
    }
}
