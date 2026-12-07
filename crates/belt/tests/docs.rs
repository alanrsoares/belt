//! The docs-site page must list every long flag in `--help`, plus every tool
//! and typed MCP browser tool exposed by `belt`, so the page cannot drift out
//! of date. Extractors live in `local_common::drift`.

use local_common::drift::{docs_page_long_flags, help_long_flags};

const PAGE: &str = include_str!("../../../apps/docs/src/content/docs/tools/belt.md");

#[test]
fn docs_page_lists_every_help_flag() {
    let missing: Vec<_> = help_long_flags(&belt::usage())
        .difference(&docs_page_long_flags(PAGE))
        .cloned()
        .collect();
    assert!(
        missing.is_empty(),
        "docs page is missing flags: {missing:?}"
    );
}

#[test]
fn docs_page_lists_every_tool_and_browser_tool() {
    let missing_tools: Vec<_> = belt::TOOLS
        .iter()
        .map(|t| t.name)
        .filter(|name| !PAGE.contains(&format!("`{name}`")))
        .collect();
    assert!(
        missing_tools.is_empty(),
        "docs page is missing tools: {missing_tools:?}"
    );

    let missing_browser: Vec<_> = belt::BROWSER_TOOLS
        .iter()
        .map(|t| t.name)
        .filter(|name| !PAGE.contains(&format!("`{name}`")))
        .collect();
    assert!(
        missing_browser.is_empty(),
        "docs page is missing MCP browser tools: {missing_browser:?}"
    );
}
