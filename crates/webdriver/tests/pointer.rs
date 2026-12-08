//! Trusted press, move and release against a real headless browser.
//! Skips when none is installed.

#![expect(clippy::unwrap_used, reason = "integration test helpers")]

use local_common::json::JsonValue;
use webdriver::browser::{find_browser, BrowserInstance};
use webdriver::cdp::PointerAt;

const PAGE: &str = "data:text/html,\
<style>div{position:absolute;left:10px;top:10px;width:80px;height:80px;background:red;touch-action:none}</style>\
<div id='b'></div><script>\
window.__p=[];\
var b=document.getElementById('b');\
b.addEventListener('pointerdown',function(e){\
var ok=true;try{b.setPointerCapture(e.pointerId)}catch(err){ok=false}\
window.__p.push(['down',e.isTrusted,ok&&b.hasPointerCapture(e.pointerId)]);\
});\
b.addEventListener('pointermove',function(e){\
if(e.buttons)window.__p.push(['move',e.isTrusted,Math.round(e.clientX),e.buttons]);\
});\
b.addEventListener('pointerup',function(e){\
window.__p.push(['up',e.isTrusted,Math.round(e.clientX)]);\
});\
</script>";

fn events(cdp: &mut webdriver::cdp::CdpSession) -> Vec<Vec<JsonValue>> {
    let log = cdp.evaluate("window.__p").unwrap();
    log.as_array()
        .unwrap()
        .iter()
        .map(|ev| ev.as_array().unwrap().to_vec())
        .collect()
}

fn kind(ev: &[JsonValue]) -> &str {
    ev[0].as_str().unwrap()
}

#[test]
fn drag_is_a_trusted_press_move_and_release() {
    if find_browser(None).is_err() {
        eprintln!("skipped: no Chromium-family browser found");
        return;
    }
    let (_browser, mut cdp) = BrowserInstance::launch(None, true, None, &[]).unwrap();
    cdp.navigate(PAGE, 10_000).unwrap();

    let err = cdp.mouse_up().unwrap_err();
    assert!(err.contains("not down"), "{err}");

    cdp.drag(
        PointerAt::Locator("#b"),
        PointerAt::Xy(200.0, 50.0),
        4,
        0,
        2_000,
    )
    .unwrap();

    let log = events(&mut cdp);
    assert_eq!(kind(&log[0]), "down", "{log:?}");
    assert_eq!(log[0][1].as_bool(), Some(true), "{log:?}");
    assert_eq!(
        log[0][2].as_bool(),
        Some(true),
        "setPointerCapture: {log:?}"
    );
    let moves: Vec<_> = log.iter().filter(|ev| kind(ev) == "move").collect();
    assert!(moves.len() >= 2, "{log:?}");
    assert!(
        moves.iter().all(|ev| ev[1].as_bool() == Some(true)),
        "{log:?}"
    );
    assert!(
        moves.iter().all(|ev| ev[3].as_f64() == Some(1.0)),
        "{log:?}"
    );
    let xs: Vec<f64> = moves.iter().map(|ev| ev[2].as_f64().unwrap()).collect();
    assert!(xs.windows(2).all(|w| w[1] >= w[0]), "{xs:?}");
    assert!(*xs.last().unwrap() >= 190.0, "{xs:?}");
    let up = log.last().unwrap();
    assert_eq!(kind(up), "up", "{log:?}");
    assert_eq!(up[1].as_bool(), Some(true), "{log:?}");

    cdp.evaluate("window.__p=[]").unwrap();
    cdp.mouse_down(PointerAt::Xy(50.0, 50.0), 2_000).unwrap();
    cdp.mouse_move(160.0, 40.0, 3, 0).unwrap();
    cdp.mouse_up().unwrap();
    let again = events(&mut cdp);
    assert_eq!(kind(&again[0]), "down", "{again:?}");
    assert!(again.iter().any(|ev| kind(ev) == "move"), "{again:?}");
    assert_eq!(kind(again.last().unwrap()), "up", "{again:?}");

    cdp.evaluate("window.__p=[]").unwrap();
    cdp.mouse_down(PointerAt::Xy(20.0, 20.0), 2_000).unwrap();
    cdp.evaluate("window.__p=[]").unwrap();
    cdp.hover("#b", 2_000).unwrap();
    let held = events(&mut cdp);
    assert!(
        held.iter()
            .any(|ev| kind(ev) == "move" && ev[3].as_f64() == Some(1.0)),
        "{held:?}"
    );
    cdp.mouse_up().unwrap();
}
