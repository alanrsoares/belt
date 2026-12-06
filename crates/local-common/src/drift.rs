//! Helpers for the docs-site drift tests.
//!
//! Every tool's `--help` text and its docs-site page
//! (`apps/docs/src/content/docs/tools/<tool>.md`) list the same flags twice.
//! These extractors let a test assert the page lists every long flag the help
//! prints, so the page cannot drift out of date silently.

use std::collections::BTreeSet;

/// Long (`--flag`) names from help lines that start the flag column: lines
/// indented up to 8 spaces whose trimmed form begins with `-`. Wrapped
/// description lines are indented deeper and are skipped, and only the flag
/// column is scanned so flags mentioned inside descriptions do not count.
pub fn help_long_flags(help: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for line in help.lines() {
        let trimmed = line.trim_start();
        let indent = line.len() - trimmed.len();
        if indent <= 8 && trimmed.starts_with('-') {
            out.extend(long_flags(flag_column(line)));
        }
        // Declarations outside the flag column: bracketed step options like
        // `[--steps N]` and wrapped alias notes like `(alias: --deps)`.
        if let Some(i) = trimmed.find('[') {
            out.extend(long_flags(&trimmed[i..]));
        }
        if let Some(i) = trimmed.find("alias:") {
            out.extend(long_flags(&trimmed[i + "alias:".len()..]));
        }
    }
    out
}

/// The flag column of a help line: everything before the run of two spaces
/// that separates the flags from their description.
fn flag_column(line: &str) -> &str {
    let trimmed = line.trim_start();
    match trimmed.find("  ") {
        Some(i) => &trimmed[..i],
        None => trimmed,
    }
}

/// Long (`--flag`) names from a docs page's option tables: the first cell of
/// every markdown table row. Aliases the help does not print may appear here;
/// the test only asserts that every help flag is present on the page.
pub fn docs_page_long_flags(page: &str) -> BTreeSet<String> {
    page.lines()
        .filter(|l| l.starts_with('|'))
        .map(|l| l.split('|').nth(1).unwrap_or_default())
        .flat_map(long_flags)
        .collect()
}

/// Every `--flag` token in a fragment of text. Punctuation glued to a token
/// by the help layout (`(alias: --deps)`, `[--steps N]`) is trimmed off.
fn long_flags(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(|c: char| c.is_whitespace() || c == ',' || c == '`' || c == '|')
        .map(str::trim)
        .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric() && c != '-' && c != '_'))
        .filter(|w| w.starts_with("--"))
        .map(String::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn description_mentions_do_not_count_as_flags() {
        let help =
            "    --webgl                 Turn off the built-in --disable-gpu so WebGL can start\n";
        let want: BTreeSet<String> = ["--webgl"].iter().map(|s| s.to_string()).collect();
        assert_eq!(help_long_flags(help), want);
    }

    #[test]
    fn bracketed_step_options_are_flags() {
        let help = "    mouse-move <x> <y> [--steps N] [--over 300ms]  Move the pointer.\n";
        let flags = help_long_flags(help);
        assert!(flags.contains("--steps") && flags.contains("--over"));
    }

    #[test]
    fn wrapped_alias_declarations_are_flags() {
        let help = "    --topological      Enforce topological package dependency order\n                       (alias: --deps)\n";
        assert!(help_long_flags(help).contains("--deps"));
    }

    #[test]
    fn docs_tables_yield_first_cell_flags() {
        let page = "| `--topological, --deps` | order |\n| :-- | :-- |\n";
        let flags = docs_page_long_flags(page);
        assert!(flags.contains("--topological") && flags.contains("--deps"));
    }
}
