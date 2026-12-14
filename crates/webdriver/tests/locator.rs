//! `role=` locators against a real headless browser. Skips when none is
//! installed, since the locator logic runs as page JavaScript.

use webdriver::browser::BrowserInstance;

const PAGE: &str = "data:text/html,<dialog open>\
<label for='book'>Book name</label><input id='book' value='Dune'>\
<span id='mail'>Email address</span><input aria-labelledby='mail'>\
<label for='ship'>Ship%0A  name</label><input id='ship' value='Ship name'>\
</dialog>";

#[test]
fn role_matches_inputs_by_label_for_and_aria_labelledby() {
    if !webdriver::browser::test_browser_available().unwrap() {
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
    if !webdriver::browser::test_browser_available().unwrap() {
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
    if !webdriver::browser::test_browser_available().unwrap() {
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

/// #115: a disabled first match yields to a later enabled one, as a hidden
/// one does; with every match disabled, the step still fails as disabled.
#[test]
fn a_disabled_first_match_yields_to_an_enabled_one() {
    if !webdriver::browser::test_browser_available().unwrap() {
        return;
    }
    let (_browser, mut cdp) = BrowserInstance::launch(None, true, None, &[]).unwrap();
    cdp.navigate(
        "data:text/html,<button disabled>Next page</button>\
         <div role=dialog><button onclick='document.title=2'>Next: Variables</button></div>\
         <button disabled>Only</button>\
         <label><input type=checkbox disabled>Gift</label>\
         <label><input type=checkbox id=gift>Gift</label>",
        10_000,
    )
    .unwrap();

    cdp.click("role=button:Next", 2_000).unwrap();
    let title = cdp.evaluate("document.title").unwrap().to_json_string();
    assert_eq!(title, "\"2\"");
    // `check` confirms on the control it clicked, not the disabled twin.
    cdp.set_checked("role=checkbox:Gift", true, 2_000).unwrap();
    let gift = cdp.evaluate("gift.checked").unwrap().to_json_string();
    assert_eq!(gift, "true");
    let err = cdp.click("role=button:Only", 300).unwrap_err();
    assert!(err.contains("matched but is disabled"), "{err}");
}

/// #57: names follow Chrome's order, so `role=` agrees with `snapshot`.
/// Content beats a `title` tooltip, and a `placeholder` names a bare field.
#[test]
fn role_names_follow_chromes_order() {
    if !webdriver::browser::test_browser_available().unwrap() {
        return;
    }
    let (_browser, mut cdp) = BrowserInstance::launch(None, true, None, &[]).unwrap();
    cdp.navigate(
        "data:text/html,<button title='Insert the date'>{{RELEASE_DATE}}</button>\
         <input placeholder='Find a variable'>",
        10_000,
    )
    .unwrap();
    cdp.wait_for("role=button:{{RELEASE_DATE}}", 2_000).unwrap();
    cdp.wait_for("role=textbox:Find a variable", 2_000).unwrap();
}

/// #73: a miss with no shared words still names the buttons that are there.
#[test]
fn a_role_miss_lists_the_same_role() {
    if !webdriver::browser::test_browser_available().unwrap() {
        return;
    }
    let (_browser, mut cdp) = BrowserInstance::launch(None, true, None, &[]).unwrap();
    cdp.navigate(
        "data:text/html,<button>Choose and order columns</button><button>Full width</button>",
        10_000,
    )
    .unwrap();
    let err = cdp
        .wait_for("role=button:Spalten auswählen und anordnen", 300)
        .unwrap_err();
    assert!(
        err.contains(
            r#"; same role: e1 button "Choose and order columns", e2 button "Full width""#
        ),
        "{err}"
    );
}

/// #83: an exact name wins over a substring, so `:Publish` picks the button
/// named "Publish" even though another button's name merely contains it.
const PUBLISH: &str = "data:text/html,\
<div><button id='folder'>Show what Publishing holds</button></div>\
<div><button id='real'>Publish</button></div>";

#[test]
fn an_exact_name_wins_over_a_substring() {
    if !webdriver::browser::test_browser_available().unwrap() {
        return;
    }
    let (_browser, mut cdp) = BrowserInstance::launch(None, true, None, &[]).unwrap();
    cdp.navigate(PUBLISH, 10_000).unwrap();

    let id = |cdp: &mut _, spec: &str| {
        let js = format!("window.__wd.find({spec:?}).id");
        webdriver::cdp::CdpSession::evaluate(cdp, &webdriver::locator::with_prelude(&js))
            .unwrap()
            .to_json_string()
    };
    // The substring form still resolves, but to the exact match.
    assert_eq!(id(&mut cdp, "role=button:Publish"), "\"real\"");
    // The explicit exact form agrees.
    assert_eq!(id(&mut cdp, r#"role=button:="Publish""#), "\"real\"");
    // A substring with no exact match still falls back to the containing one.
    cdp.wait_for("role=button:Publishing", 2_000).unwrap();
}

/// #84: a `<fieldset>` is a `group` named by its `<legend>`, and a `<table>`
/// is named by its `<caption>`.
const GROUPS: &str = "data:text/html,\
<fieldset id='fs'><legend>Billing details</legend>\
<input id='cc' aria-label='Number'></fieldset>\
<table id='tbl'><caption>Shipping rates</caption><tr><td>1</td></tr></table>\
<section id='named' aria-label='Pricing'>x</section>";

#[test]
fn fieldset_and_table_take_implicit_roles_and_names() {
    if !webdriver::browser::test_browser_available().unwrap() {
        return;
    }
    let (_browser, mut cdp) = BrowserInstance::launch(None, true, None, &[]).unwrap();
    cdp.navigate(GROUPS, 10_000).unwrap();

    let id = |cdp: &mut _, spec: &str| {
        let js = format!("window.__wd.find({spec:?})?.id ?? 'none'");
        webdriver::cdp::CdpSession::evaluate(cdp, &webdriver::locator::with_prelude(&js))
            .unwrap()
            .to_json_string()
    };
    assert_eq!(id(&mut cdp, "role=group:Billing details"), "\"fs\"");
    assert_eq!(id(&mut cdp, "role=table:Shipping rates"), "\"tbl\"");
    // A named <section> is a region; the fieldset's legend is its name, not
    // the inner input's.
    assert_eq!(id(&mut cdp, "role=region:Pricing"), "\"named\"");
    assert_eq!(id(&mut cdp, "role=textbox:Number"), "\"cc\"");
}

/// Review fixes on #91: visibility before the exact pick, authored region
/// names only, case-insensitive explicit roles, aria-label over legend, a
/// fieldset's own legend only, and collapsed query whitespace.
const EDGES: &str = "data:text/html,\
<div hidden><button id='hidden'>Publish</button></div>\
<button id='shown'>Publish now</button>\
<section id='bare'><p>Intro text</p></section>\
<div id='tab' role='Tab'>Home</div>\
<fieldset id='pay' aria-label='Payment'><legend>Billing details</legend></fieldset>\
<fieldset id='outer'><fieldset id='inner'><legend>Address</legend></fieldset></fieldset>\
<button id='save'>Save changes</button>";

#[test]
fn role_locators_match_chromes_tree_on_edge_cases() {
    if !webdriver::browser::test_browser_available().unwrap() {
        return;
    }
    let (_browser, mut cdp) = BrowserInstance::launch(None, true, None, &[]).unwrap();
    cdp.navigate(EDGES, 10_000).unwrap();

    let id = |cdp: &mut _, spec: &str, visible: bool| {
        let js = format!("window.__wd.find({spec:?}, {visible})?.id ?? 'none'");
        webdriver::cdp::CdpSession::evaluate(cdp, &webdriver::locator::with_prelude(&js))
            .unwrap()
            .to_json_string()
    };
    // A hidden exact match yields to a visible substring match...
    assert_eq!(id(&mut cdp, "role=button:Publish", true), "\"shown\"");
    // ...but `:=` stays strict, and the hidden match still comes back.
    assert_eq!(id(&mut cdp, "role=button:=Publish", true), "\"hidden\"");
    assert_eq!(id(&mut cdp, "role=region", false), "\"none\"");
    assert_eq!(id(&mut cdp, "role=tab:Home", false), "\"tab\"");
    assert_eq!(id(&mut cdp, "role=group:Payment", false), "\"pay\"");
    assert_eq!(id(&mut cdp, "role=group:Address", false), "\"inner\"");
    assert_eq!(
        id(&mut cdp, r#"role=button:="Save   changes""#, false),
        "\"save\""
    );
}

/// The hit note keeps the element's case, and never prints a field's value.
const NOTES: &str = "data:text/html,\
<button>Show what Publishing holds</button>\
<input type='password' value='hunter2'>";

#[test]
fn hit_notes_keep_case_and_hide_values() {
    if !webdriver::browser::test_browser_available().unwrap() {
        return;
    }
    let (_browser, mut cdp) = BrowserInstance::launch(None, true, None, &[]).unwrap();
    cdp.navigate(NOTES, 10_000).unwrap();

    cdp.wait_for("role=button:Publish", 2_000).unwrap();
    assert_eq!(
        cdp.take_hit_note().as_deref(),
        Some("button \"Show what Publishing holds\"")
    );
    cdp.wait_for("role=textbox:hunter", 2_000).unwrap();
    assert_eq!(cdp.take_hit_note(), None);
}

/// Names come from content only for roles that allow it, contextual roles
/// follow their surroundings, and table, input and list roles are implicit.
const ROLES: &str = "data:text/html,\
<div role='dialog' id='dlg'><h2>Delete file?</h2><button id='ok'>OK</button></div>\
<div role='dialog' id='named' aria-labelledby='t'><h2 id='t'>Rename</h2></div>\
<form id='bare'><input id='q' list='opts'><datalist id='opts'></datalist></form>\
<form id='search' aria-label='Search'></form>\
<header id='page'>Site</header><article><header id='card'>Card</header></article>\
<table><thead><tr><th id='col'>Plan</th></tr></thead>\
<tbody><tr id='row'><th id='rh'>Pro</th><td id='cell'>$9</td></tr></tbody></table>\
<input id='vol' type='range' aria-label='Volume'><input id='qty' type='number' aria-label='Qty'>\
<select id='many' multiple aria-label='Tags'><option>a</option></select>\
<img id='deco' alt='' src='x.png'><figure id='fig'><figcaption>Chart</figcaption></figure>";

#[test]
fn implicit_roles_and_content_names_follow_chrome() {
    if !webdriver::browser::test_browser_available().unwrap() {
        return;
    }
    let (_browser, mut cdp) = BrowserInstance::launch(None, true, None, &[]).unwrap();
    cdp.navigate(ROLES, 10_000).unwrap();

    let id = |cdp: &mut _, spec: &str| {
        let js = format!("window.__wd.find({spec:?})?.id ?? 'none'");
        webdriver::cdp::CdpSession::evaluate(cdp, &webdriver::locator::with_prelude(&js))
            .unwrap()
            .to_json_string()
    };
    let cases = [
        // A dialog is not named by its content, only by aria-labelledby.
        ("role=dialog:Delete", "none"),
        ("role=dialog:Rename", "named"),
        ("role=form", "search"),
        ("role=combobox", "q"),
        ("role=banner", "page"),
        ("role=columnheader:Plan", "col"),
        ("role=rowheader:Pro", "rh"),
        ("role=cell:$9", "cell"),
        ("role=row:Pro", "row"),
        ("role=slider:Volume", "vol"),
        ("role=spinbutton:Qty", "qty"),
        ("role=listbox:Tags", "many"),
        ("role=img", "none"),
        ("role=figure:Chart", "fig"),
    ];
    for (spec, want) in cases {
        assert_eq!(id(&mut cdp, spec), format!("\"{want}\""), "{spec}");
    }
}
