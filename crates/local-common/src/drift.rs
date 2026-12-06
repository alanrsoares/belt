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
    help.lines()
        .filter(|l| l.len() - l.trim_start().len() <= 8 && l.trim_start().starts_with('-'))
        .flat_map(|l| long_flags(flag_column(l)))
        .collect()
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

/// Every `--flag` token in a fragment of text.
fn long_flags(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(|c: char| c.is_whitespace() || c == ',' || c == '`')
        .map(str::trim)
        .filter(|w| w.starts_with("--"))
        .map(String::from)
}
