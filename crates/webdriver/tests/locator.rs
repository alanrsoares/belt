//! `role=` locators against a real headless browser. Skips when none is
//! installed, since the locator logic runs as page JavaScript.

use webdriver::browser::{find_browser, BrowserInstance};

const PAGE: &str = "data:text/html,<dialog open>\
<label for='book'>Book name</label><input id='book' value='Dune'>\
<span id='mail'>Email address</span><input aria-labelledby='mail'>\
<label for='ship'>Ship%0A  name</label><input id='ship' value='Ship name'>\
</dialog>";

#[test]
fn role_matches_inputs_by_label_for_and_aria_labelledby() {
    if find_browser(None).is_err() {
        eprintln!("skipped: no Chromium-family browser found");
        return;
    }
    let (_browser, mut cdp) = BrowserInstance::launch(None, true, None, &[]).unwrap();
    cdp.navigate(PAGE, 10_000).unwrap();

    // The first field is filled: its value must not hide its label.
    cdp.wait_for("role=textbox:Book name", 2_000).unwrap();
    cdp.wait_for("role=textbox:Email address", 2_000).unwrap();
    // A line break in the label still matches a single space.
    cdp.wait_for("role=textbox:Ship name", 2_000).unwrap();
    assert!(cdp.wait_for("role=textbox:Password", 500).is_err());
}

const SCOPED: &str = "data:text/html,<button id='bar'>Delete</button>\
<div role='alertdialog'><button id='dlg'>Delete</button><p>Sure?</p></div>\
<button aria-label='A >> B'>Odd</button><div>Don't <button>Go</button></div>";

#[test]
fn chaining_scopes_a_locator_to_a_container() {
    if find_browser(None).is_err() {
        eprintln!("skipped: no Chromium-family browser found");
        return;
    }
    let (_browser, mut cdp) = BrowserInstance::launch(None, true, None, &[]).unwrap();
    cdp.navigate(SCOPED, 10_000).unwrap();

    let id = |cdp: &mut _, spec: &str| {
        let js = format!("window.__wd.find({spec:?}).id");
        webdriver::cdp::CdpSession::evaluate(cdp, &webdriver::locator::with_prelude(&js))
            .unwrap()
            .to_json_string()
    };
    assert_eq!(id(&mut cdp, "role=button:Delete"), "\"bar\"");
    assert_eq!(
        id(&mut cdp, "role=alertdialog >> role=button:Delete"),
        "\"dlg\""
    );
    assert_eq!(
        id(&mut cdp, "sel=[role=alertdialog] >> text=Delete"),
        "\"dlg\""
    );
    assert!(cdp
        .wait_for("role=alertdialog >> role=button:Save", 300)
        .is_err());
}

const TWIN: &str =
    "data:text/html,<a href='%23' onclick='document.title=1' style='display:none'>Go</a>\
<a href='%23' onclick='document.title=2'>Go</a><p hidden>Only</p>";

#[test]
fn a_hidden_first_match_yields_to_a_visible_one() {
    if find_browser(None).is_err() {
        eprintln!("skipped: no Chromium-family browser found");
        return;
    }
    let (_browser, mut cdp) = BrowserInstance::launch(None, true, None, &[]).unwrap();
    cdp.navigate(TWIN, 10_000).unwrap();

    cdp.click("role=link:Go", 2_000).unwrap();
    let title = cdp.evaluate("document.title").unwrap().to_json_string();
    assert_eq!(title, "\"2\"");
    assert!(cdp.is_visible("text=Go").unwrap());
    // Every match hidden: still the visibility error.
    let err = cdp.wait_for("text=Only", 300).unwrap_err();
    assert!(err.contains("matched but is not visible"), "{err}");
}
