//! `expect-*`, `select`, `check`, `emulate`, `--init-script` and `type`'s
//! caret against a real headless browser. Skips when none is installed.

#![expect(clippy::unwrap_used, reason = "integration test helpers")]

mod common;

use common::{eval, launch, serve};
use webdriver::dsl::{Emulation, StorageOp};

const PAGE: &str = "data:text/html,<main>\
<p id='status'>Saved  3%0A  items</p><ul><li>a</li><li>b</li><li hidden>c</li></ul>\
<label>Size <select id='size'><option value='s'>Small</option><option value='l'>Large</option></select></label>\
<label><input type='checkbox' id='gift'> Gift wrap</label>\
<div role='switch' aria-checked='false' id='sw' onclick=\"this.setAttribute('aria-checked', String(this.getAttribute('aria-checked') !== 'true'))\">Dark</div>\
<span id='stuck'>Stuck <input type='checkbox' onclick='return false'></span>\
<div contenteditable id='ed'>Hello world</div>\
</main><script>document.getElementById('size').addEventListener('change', (e) => document.title = e.target.value)</script>";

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
    // An unknown ref fails at once: waiting cannot add it.
    let start = std::time::Instant::now();
    let stale = cdp.expect_text("ref=e99", "x", 5_000).unwrap_err();
    assert!(stale.starts_with("unknown reference 'e99'"), "{stale}");
    assert!(
        start.elapsed() < std::time::Duration::from_secs(2),
        "{stale}"
    );
    let start = std::time::Instant::now();
    let stale = cdp.click("ref=e99", 5_000).unwrap_err();
    assert!(stale.starts_with("unknown reference 'e99'"), "{stale}");
    assert!(
        start.elapsed() < std::time::Duration::from_secs(2),
        "{stale}"
    );
    // A hidden inner copy of the text does not hide the visible button.
    eval(
        &mut cdp,
        "document.body.insertAdjacentHTML('beforeend', '<button>Publish<span hidden>Publish</span></button>')",
    );
    cdp.expect_count("text=Publish", 1, 1_000).unwrap();
    // An empty value would match any text.
    let empty = cdp.expect_text("#status", " ", 200).unwrap_err();
    assert!(empty.contains("non-empty"), "{empty}");
    // A lookup that fails is retried until the timeout, as a click's is.
    let bad = cdp.expect_count("sel=[[", 0, 200).unwrap_err();
    assert!(bad.contains("after 200ms"), "{bad}");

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
    eval(
        &mut cdp,
        "document.body.insertAdjacentHTML('beforeend', '<select id=dup><option value=x>First</option><option value=x>Second</option></select><select id=grp><option>Open</option><optgroup disabled label=G><option>Shut</option></optgroup></select>')",
    );
    // Two options share a value: the one asked for is the one chosen.
    assert_eq!(
        cdp.select_option("#dup", "Second", 1_000).unwrap(),
        "Second"
    );
    assert_eq!(
        eval(&mut cdp, "document.getElementById('dup').selectedIndex"),
        "1"
    );
    let shut = cdp.select_option("#grp", "Shut", 1_000).unwrap_err();
    assert!(shut.contains("is disabled"), "{shut}");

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
    // A switch that replaces its own node on click.
    eval(
        &mut cdp,
        "document.body.insertAdjacentHTML('beforeend', '<div role=switch aria-checked=false id=re>Wifi</div>'); \
         document.getElementById('re').onclick = function () { const n = this.cloneNode(true); n.setAttribute('aria-checked', 'true'); this.replaceWith(n); }; 1",
    );
    cdp.set_checked("#re", true, 1_000).unwrap();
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

    // Geolocation needs a secure origin; about:blank's opaque one has none,
    // but loopback http counts. Local, so the test runs offline.
    cdp.navigate(&serve(""), 10_000).unwrap();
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

#[test]
fn storage_survives_a_failed_navigation_and_applies_once() {
    let Some((_b, mut cdp)) = launch() else {
        return;
    };
    cdp.queue_storage(&StorageOp::Set {
        key: "k".into(),
        value: "v".into(),
    });
    assert!(cdp.navigate("not a url", 2_000).is_err());
    let page = serve("");
    cdp.navigate(&page, 10_000).unwrap();
    assert_eq!(eval(&mut cdp, "localStorage.getItem('k')"), "\"v\"");
    // The seed is gone: a reload keeps what the page wrote.
    eval(&mut cdp, "localStorage.setItem('k', 'page')");
    cdp.reload(10_000).unwrap();
    assert_eq!(eval(&mut cdp, "localStorage.getItem('k')"), "\"page\"");
}

#[test]
fn eval_steps_can_redeclare_const_and_keep_completion_values() {
    let Some((_b, mut cdp)) = launch() else {
        return;
    };
    cdp.navigate("data:text/html,<h1>One</h1><h2>Two</h2>", 10_000)
        .unwrap();
    let step = |cdp: &mut webdriver::cdp::CdpSession, js: &str| {
        cdp.evaluate_step(js).unwrap().to_json_string()
    };
    assert_eq!(
        step(
            &mut cdp,
            "const c = document.querySelector('h1'); c.textContent"
        ),
        "\"One\""
    );
    assert_eq!(
        step(
            &mut cdp,
            "const c = document.querySelector('h2'); c.textContent"
        ),
        "\"Two\""
    );
    // Top-level await and object literals still work.
    assert_eq!(step(&mut cdp, "await Promise.resolve(7)"), "7");
    assert_eq!(step(&mut cdp, "({a: 1})"), "{\"a\":1}");
    // #116: a Promise result is awaited too, and a rejection is an error.
    assert_eq!(step(&mut cdp, "(async () => 42)()"), "42");
    assert_eq!(step(&mut cdp, "(async () => ({b: [2]}))()"), "{\"b\":[2]}");
    let err = cdp
        .evaluate_step("(async () => { throw new Error('nope') })()")
        .unwrap_err();
    assert!(err.contains("nope"), "{err}");
}

/// A control that is still disabled is waited for, then acted on once it is
/// enabled; one that stays disabled fails `disabled` instead of `ok`.
#[test]
fn actions_wait_until_the_element_is_enabled() {
    let Some((_b, mut cdp)) = launch() else {
        return;
    };
    cdp.navigate(
        "data:text/html,<button id='late' disabled onclick=\"document.title='clicked'\">Save</button>\
<button id='aria' aria-disabled='true'>Aria</button>\
<fieldset disabled><input id='inner'></fieldset>\
<label for='box'>Box</label><input type='checkbox' id='box' disabled>\
<div aria-disabled='true'><button id='nested'>Nested</button></div>",
        10_000,
    )
    .unwrap();

    eval(
        &mut cdp,
        "setTimeout(() => document.getElementById('late').disabled = false, 200)",
    );
    cdp.click("role=button:Save", 3_000).unwrap();
    assert_eq!(eval(&mut cdp, "document.title"), "\"clicked\"");

    for (spec, act) in [
        ("#aria", "click"),
        ("#nested", "click"),
        ("#inner", "fill"),
        ("text=Box", "check"),
    ] {
        let err = match act {
            "click" => cdp.click(spec, 200),
            "fill" => cdp.type_text(spec, "x", true, 200),
            _ => cdp.set_checked(spec, true, 200),
        }
        .unwrap_err();
        assert!(err.contains("is disabled after 200ms"), "{spec}: {err}");
    }

    // Reading and waiting do not care whether it is enabled.
    cdp.wait_for("#aria", 200).unwrap();
}

#[test]
fn markdown_keeps_structure_and_drops_chrome() {
    let Some((_b, mut cdp)) = launch() else {
        return;
    };
    let url = serve(
        "<title>Doc</title><nav><a href='/x'>Menu</a></nav><main>\
         <h1>Guide</h1><p>Read <a href='/a'>this</a> and <b>that</b>.</p>\
         <div>Loose <em>text</em> <div>inner block</div></div>\
         <ul><li>one<ul><li>nested</li></ul></li><li>two</li></ul>\
         <pre>let x = 1;</pre><table><tr><th>k</th><th>v</th></tr><tr><td>a</td><td>1</td></tr></table>\
         <p hidden>secret</p><script>var no = 1;</script></main><footer>foot</footer>",
    );
    cdp.navigate(&url, 10_000).unwrap();
    let md = cdp.page_markdown(None, 0).unwrap();
    let want = format!(
        "Title: Doc\nURL: {url}\n\n# Guide\n\nRead [this]({url}a) and **that**.\n\nLoose *text*\n\n\
         inner block\n\n- one\n  - nested\n- two\n\n```\nlet x = 1;\n```\n\n\
         | k | v |\n| --- | --- |\n| a | 1 |"
    );
    assert_eq!(md, want);
    assert!(cdp.page_markdown(Some("css=#nope"), 0).is_err());
}

#[test]
fn a_viewport_has_a_pixel_ratio() {
    let Some((_b, mut cdp)) = launch() else {
        return;
    };
    cdp.set_viewport("390x844@3".parse().unwrap()).unwrap();
    cdp.navigate(PAGE, 10_000).unwrap();
    let size = "[innerWidth, innerHeight, devicePixelRatio].join()";
    assert_eq!(eval(&mut cdp, size), "\"390,844,3\"");
    // A PNG keeps its width and height at bytes 16 to 24.
    let png = cdp.capture_screenshot(false, None).unwrap();
    assert_eq!(png[16..24], [0, 0, 4, 146, 0, 0, 9, 228]);
}

/// Through the binary, because the step launches a browser of its own.
#[test]
fn a_sheet_shows_each_picture_and_leaves_the_page() {
    let Some((_b, mut cdp)) = launch() else {
        return;
    };
    let dir = std::env::temp_dir().join(format!("wd-sheet-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for colour in ["red", "blue"] {
        cdp.navigate(&format!("data:text/html,<body bgcolor={colour}>"), 10_000)
            .unwrap();
        std::fs::write(
            dir.join(format!("{colour}.png")),
            cdp.capture_screenshot(false, None).unwrap(),
        )
        .unwrap();
    }
    std::fs::write(dir.join("not.png"), "text").unwrap();
    let run = |steps: &[&str]| {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_belt-webdriver"))
            .current_dir(&dir)
            .args(["data:text/html,<title>kept</title>", "viewport", "500x400"])
            .args(steps)
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr)
    };

    let said = run(&[
        "sheet",
        "all.png",
        "red.png",
        "blue.png",
        "eval",
        "document.title + innerWidth",
    ]);
    assert!(said.contains("kept500"), "{said}");

    let sheet = local_common::base64::encode(&std::fs::read(dir.join("all.png")).unwrap());
    let colours = format!(
        "(async () => {{
            const img = new Image();
            img.src = 'data:image/png;base64,{sheet}';
            await img.decode();
            const ctx = document.createElement('canvas').getContext('2d');
            const at = (x) => {{
                ctx.drawImage(img, -x, -20);
                return [...ctx.getImageData(0, 0, 1, 1).data.slice(0, 3)].join();
            }};
            return [img.width, at(100), at(744)].join(' ');
        }})()"
    );
    assert_eq!(eval(&mut cdp, &colours), "\"1288 255,0,0 0,0,255\"");

    for (file, why) in [
        ("gone.png", "failed to read 'gone.png'"),
        ("not.png", "'not.png' is not a picture"),
    ] {
        let said = run(&["sheet", "bad.png", "red.png", file]);
        assert!(said.contains(why), "{said}");
        assert!(!dir.join("bad.png").exists());
    }
    let _ = std::fs::remove_dir_all(&dir);
}
