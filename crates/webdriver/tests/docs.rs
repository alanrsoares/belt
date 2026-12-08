//! The docs-site page must list every long flag in `--help`, so the page
//! cannot drift out of date. Extractors live in `local_common::drift`.

#![expect(clippy::expect_used, reason = "integration test helpers")]

use local_common::drift::{docs_page_long_flags, help_long_flags};
use local_common::term::Colour;

const PAGE: &str = include_str!("../../../apps/docs/content/tools/webdriver.md");

fn help() -> String {
    let mut buf = Vec::new();
    webdriver::cli::print_help(&mut buf, &Colour::new(false));
    String::from_utf8(buf).expect("help is UTF-8")
}

#[test]
fn docs_page_lists_every_help_flag() {
    let missing: Vec<_> = help_long_flags(&help())
        .difference(&docs_page_long_flags(PAGE))
        .cloned()
        .collect();
    assert!(
        missing.is_empty(),
        "docs page is missing flags: {missing:?}"
    );
}
