//! Scroll, zoom and a scene entrance against a real headless browser.
//! Skips when none is installed.

use local_common::json::JsonValue;
use webdriver::browser::BrowserInstance;
use webdriver::dsl::{Edge, Entrance};

const PAGE: &str = "data:text/html,\
<title>A</title>\
<div id='pane' style='height:80px;overflow:auto'><div id='item' style='margin-top:600px;height:20px'>item</div></div>\
<div id='far' style='margin-top:2400px;height:30px'>far</div>";

const NEXT: &str = "data:text/html,<title>B</title>next";

fn num(v: &JsonValue) -> f64 {
    v.as_f64().unwrap_or(0.0)
}

#[test]
fn scroll_zoom_and_a_scene_wipe() {
    if !webdriver::browser::test_browser_available().unwrap() {
        return;
    }
    let (_browser, mut cdp) = BrowserInstance::launch(None, true, None, &[]).unwrap();
    cdp.navigate(PAGE, 10_000).unwrap();

    cdp.scroll_to("#item", 0, 3_000).unwrap();
    let pane = num(&cdp
        .evaluate("document.getElementById('pane').scrollTop")
        .unwrap());
    assert!(pane > 200.0, "inner pane scrollTop {pane}");

    cdp.scroll_to("#far", 0, 3_000).unwrap();
    let y = num(&cdp.evaluate("window.scrollY").unwrap());
    assert!(y > 1000.0, "window scrollY {y}");

    cdp.zoom_to("#far", 2.0, 0, 3_000).unwrap();
    let transform = cdp
        .evaluate("document.body.style.transform")
        .unwrap()
        .as_str()
        .unwrap_or("")
        .to_string();
    assert!(
        transform.contains('2'),
        "expected a 2x scale, got {transform}"
    );

    cdp.zoom_out(0).unwrap();
    let cleared = cdp
        .evaluate("document.body.style.transform")
        .unwrap()
        .as_str()
        .unwrap_or("")
        .to_string();
    assert!(cleared.is_empty(), "zoom out left {cleared}");

    // The first scene has no outgoing picture. The second one can wipe.
    cdp.arm_scene("Open".into(), Entrance::Cut, Edge::Left, 0)
        .unwrap();
    cdp.play_scene_here().unwrap();
    cdp.arm_scene("Next".into(), Entrance::Wipe, Edge::Left, 0)
        .unwrap();
    cdp.navigate(NEXT, 10_000).unwrap();
    assert_eq!(cdp.title().unwrap(), "B");
    assert_eq!(
        cdp.evaluate("document.getElementById('__wd_scene')")
            .unwrap(),
        JsonValue::Null
    );
}

/// #57: a target in a right-hand panel the scroll cannot centre stays in
/// frame once zoomed, instead of being scaled off the right edge.
#[test]
fn zoom_keeps_a_side_panel_target_in_frame() {
    if !webdriver::browser::test_browser_available().unwrap() {
        return;
    }
    let (_browser, mut cdp) = BrowserInstance::launch(None, true, None, &[]).unwrap();
    cdp.set_viewport("1600x900".parse().unwrap()).unwrap();
    cdp.navigate(
        "data:text/html,<body style='margin:0;display:flex;height:100vh'>\
         <main style='flex:1'>tree</main>\
         <aside style='width:300px;overflow:auto'><div style='height:520px'></div>\
         <input id='t' style='width:277px;height:32px' value='Default'>\
         <div style='height:2000px'></div></aside></body>",
        10_000,
    )
    .unwrap();
    cdp.zoom_to("#t", 1.6, 0, 3_000).unwrap();
    let r = cdp
        .evaluate("(() => { const r = document.getElementById('t').getBoundingClientRect(); return [r.left, r.right, r.top, r.bottom]; })()")
        .unwrap();
    let v: Vec<f64> = r.as_array().unwrap().iter().map(num).collect();
    assert!(v[0] >= 0.0 && v[1] <= 1600.0, "x out of frame: {v:?}");
    assert!(v[2] >= 0.0 && v[3] <= 900.0, "y out of frame: {v:?}");
}

/// #120: a new size mid-recording would stretch every later frame.
#[test]
fn a_recording_refuses_another_viewport_size() {
    if !webdriver::browser::test_browser_available().unwrap() {
        return;
    }
    let args = ["--force-device-scale-factor=1.1".to_string()];
    let (_browser, mut cdp) = BrowserInstance::launch(None, true, None, &args).unwrap();
    // No `viewport` yet: the browser's own size and ratio are the ones to keep.
    let size = cdp.evaluate("[innerWidth, innerHeight]").unwrap();
    let [w, h] = [0, 1].map(|i| num(&size.as_array().unwrap()[i]).to_string());
    let (w, h): (u32, u32) = (w.parse().unwrap(), h.parse().unwrap());
    let dir = std::env::temp_dir().join(format!("wd-viewport-take-{}", std::process::id()));
    cdp.start_take(dir.clone(), "out.mp4").unwrap();
    cdp.set_viewport(format!("{w}x{h}@1.1").parse().unwrap())
        .unwrap();
    for other in ["390x844@1.1".to_string(), format!("{w}x{h}")] {
        let err = cdp.set_viewport(other.parse().unwrap()).unwrap_err();
        assert!(err.contains("'record stop'"), "{other}: {err}");
    }
    assert_eq!(
        cdp.evaluate("innerWidth").unwrap().to_json_string(),
        w.to_string()
    );
    cdp.abandon_take();
    cdp.set_viewport("390x844".parse().unwrap()).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}
