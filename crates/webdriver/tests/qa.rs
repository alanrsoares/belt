//! `expect-*`, `select`, `check`, `emulate`, `--init-script` and `type`'s
//! caret against a real headless browser. Skips when none is installed.

use webdriver::browser::{find_browser, BrowserInstance};
use webdriver::cdp::CdpSession;
use webdriver::dsl::Emulation;

const PAGE: &str = "data:text/html,<main>\
<p id='status'>Saved  3%0A  items</p><ul><li>a</li><li>b</li><li hidden>c</li></ul>\
<label>Size <select id='size'><option value='s'>Small</option><option value='l'>Large</option></select></label>\
<label><input type='checkbox' id='gift'> Gift wrap</label>\
<div role='switch' aria-checked='false' id='sw' onclick=\"this.setAttribute('aria-checked', String(this.getAttribute('aria-checked') !== 'true'))\">Dark</div>\
<span id='stuck'>Stuck <input type='checkbox' onclick='return false'></span>\
<div contenteditable id='ed'>Hello world</div>\
</main><script>document.getElementById('size').addEventListener('change', (e) => document.title = e.target.value)</script>";

fn launch() -> Option<(BrowserInstance, CdpSession)> {
    if find_browser(None).is_err() {
        eprintln!("skipped: no Chromium-family browser found");
        return None;
    }
    Some(BrowserInstance::launch(None, true, None, &[]).unwrap())
}

fn eval(cdp: &mut CdpSession, js: &str) -> String {
    cdp.evaluate(js).unwrap().to_json_string()
}

#[test]
fn expectations_wait_and_explain_a_miss() {
    let Some((_b, mut cdp)) = launch() else {
        return;
    };
    cdp.navigate(PAGE, 10_000).unwrap();

    cdp.expect_text("#status", "Saved 3 items", 1_000).unwrap();
    let miss = cdp.expect_text("#status", "Failed", 200).unwrap_err();
    assert!(miss.contains("it reads 'Saved 3 items'"), "{miss}");

    // The hidden item does not count.
    cdp.expect_count("role=listitem", 2, 1_000).unwrap();
    cdp.expect_count("text=nothing like this", 0, 1_000)
        .unwrap();
    let miss = cdp.expect_count("li", 3, 200).unwrap_err();
    assert!(miss.contains("found 2"), "{miss}");
    assert!(cdp.expect_count("ref=e1", 1, 200).is_err());

    // Text that turns up later passes once it does.
    eval(
        &mut cdp,
        "setTimeout(() => document.getElementById('status').textContent = 'Done', 150)",
    );
    cdp.expect_text("#status", "Done", 2_000).unwrap();
}

#[test]
fn select_and_check_act_like_a_person() {
    let Some((_b, mut cdp)) = launch() else {
        return;
    };
    cdp.navigate(PAGE, 10_000).unwrap();

    // By label text through the <label>, then by value; change fires.
    assert_eq!(
        cdp.select_option("text=Size", "Large", 1_000).unwrap(),
        "Large"
    );
    assert_eq!(eval(&mut cdp, "document.title"), "\"l\"");
    assert_eq!(cdp.select_option("#size", "s", 1_000).unwrap(), "Small");
    let miss = cdp.select_option("#size", "Huge", 1_000).unwrap_err();
    assert!(miss.contains("it has: Small, Large"), "{miss}");
    assert!(cdp.select_option("#status", "x", 1_000).is_err());

    cdp.set_checked("text=Gift wrap", true, 1_000).unwrap();
    assert_eq!(
        eval(&mut cdp, "document.getElementById('gift').checked"),
        "true"
    );
    // Already checked: no click, so it stays checked.
    cdp.set_checked("#gift", true, 1_000).unwrap();
    assert_eq!(
        eval(&mut cdp, "document.getElementById('gift').checked"),
        "true"
    );
    cdp.set_checked("#gift", false, 1_000).unwrap();
    assert_eq!(
        eval(&mut cdp, "document.getElementById('gift').checked"),
        "false"
    );

    cdp.set_checked("role=switch:Dark", true, 1_000).unwrap();
    assert_eq!(
        eval(
            &mut cdp,
            "document.getElementById('sw').getAttribute('aria-checked')"
        ),
        "\"true\""
    );
    let stuck = cdp.set_checked("#stuck", true, 1_000).unwrap_err();
    assert!(stuck.contains("did not change state"), "{stuck}");
    assert!(cdp.set_checked("#status", true, 1_000).is_err());
}

#[test]
fn type_appends_at_the_end_of_an_editable_block() {
    let Some((_b, mut cdp)) = launch() else {
        return;
    };
    cdp.navigate(PAGE, 10_000).unwrap();
    cdp.type_text("#ed", "!", false, 1_000).unwrap();
    assert_eq!(
        eval(&mut cdp, "document.getElementById('ed').textContent"),
        "\"Hello world!\""
    );
}

#[test]
fn emulate_and_init_scripts_reach_the_page() {
    let Some((_b, mut cdp)) = launch() else {
        return;
    };
    cdp.add_init_script("window.__init = (window.__init || 0) + 1")
        .unwrap();
    cdp.navigate(PAGE, 10_000).unwrap();
    assert_eq!(eval(&mut cdp, "window.__init"), "1");

    cdp.emulate(&Emulation::Media {
        feature: "prefers-color-scheme".into(),
        value: "dark".into(),
    })
    .unwrap();
    cdp.emulate(&Emulation::Media {
        feature: "prefers-reduced-motion".into(),
        value: "reduce".into(),
    })
    .unwrap();
    // The second feature keeps the first.
    assert_eq!(
        eval(
            &mut cdp,
            "matchMedia('(prefers-color-scheme: dark)').matches && matchMedia('(prefers-reduced-motion: reduce)').matches"
        ),
        "true"
    );

    cdp.emulate(&Emulation::UserAgent("BeltBot/1".into()))
        .unwrap();
    assert_eq!(eval(&mut cdp, "navigator.userAgent"), "\"BeltBot/1\"");

    cdp.emulate(&Emulation::Touch(true)).unwrap();
    assert_eq!(eval(&mut cdp, "navigator.maxTouchPoints"), "5");

    // Geolocation needs a secure origin; about:blank's opaque one has none.
    cdp.navigate("https://example.com", 10_000).unwrap();
    assert_eq!(eval(&mut cdp, "window.__init"), "1");
    cdp.emulate(&Emulation::Geolocation {
        latitude: -36.85,
        longitude: 174.76,
    })
    .unwrap();
    assert_eq!(
        eval(
            &mut cdp,
            "new Promise((ok, no) => navigator.geolocation.getCurrentPosition((p) => ok(p.coords.latitude), (e) => no(e.message)))"
        ),
        "-36.85"
    );
}

#[test]
fn a_locator_miss_names_near_snapshot_nodes() {
    let Some((_b, mut cdp)) = launch() else {
        return;
    };
    cdp.navigate(
        "data:text/html,<button>Save changes</button><a href='/'>Home</a>",
        10_000,
    )
    .unwrap();
    let miss = cdp.click("role=button:Save all", 200).unwrap_err();
    assert!(miss.contains("did you mean e"), "{miss}");
    assert!(miss.contains("button \"Save changes\""), "{miss}");
    assert!(!miss.contains("Home"), "{miss}");
}

#[test]
fn expect_attr_waits_and_quotes_the_value() {
    let Some((_b, mut cdp)) = launch() else {
        return;
    };
    cdp.navigate(
        "data:text/html,<button aria-expanded='false' onclick=\"setTimeout(() => this.setAttribute('aria-expanded', 'true'), 100)\">Relations</button>",
        10_000,
    )
    .unwrap();
    let miss = cdp
        .expect_attr("role=button:Relations", "aria-expanded", "true", 200)
        .unwrap_err();
    assert!(miss.contains("aria-expanded=\"false\""), "{miss}");
    cdp.click("role=button:Relations", 1_000).unwrap();
    cdp.expect_attr("role=button:Relations", "aria-expanded", "true", 2_000)
        .unwrap();
    let none = cdp
        .expect_attr("role=button:Relations", "data-x", "1", 100)
        .unwrap_err();
    assert!(none.contains("no data-x attribute"), "{none}");
}
