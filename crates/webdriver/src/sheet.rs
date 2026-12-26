//! `sheet`: several pictures from disk on one, each under its name.

use crate::browser::BrowserInstance;
use local_common::base64;
use local_common::json::JsonValue;
use std::fs;
use std::path::Path;

const COLUMNS: usize = 6;
/// The sheet is about this wide, and a picture on it at most `PICTURE_WIDTH`.
const WIDTH: usize = 1980;
const PICTURE_WIDTH: usize = 640;
const GAP: usize = 4;
/// Chrome repeats the top of the page below this height.
const MAX_HEIGHT: f64 = 16_384.0;

const ADD_JS: &str = r"(async (label, src, width) => {
    const figure = document.createElement('figure');
    figure.style.cssText = `margin:0;width:${width}px;overflow-wrap:anywhere`;
    const img = new Image();
    img.style.cssText = 'display:block;max-width:100%';
    img.src = src;
    await img.decode();
    figure.append(img, label);
    document.body.append(figure);
})";

/// Draw `files` on one PNG, in a headless browser of its own: the page that
/// the run drives, its viewport and its recording stay as they are.
pub(crate) fn draw(
    files: &[String],
    browser: Option<&str>,
    browser_args: &[String],
) -> Result<Vec<u8>, String> {
    let pictures = files
        .iter()
        .map(|f| fs::read(f).map_err(|e| format!("failed to read '{f}': {e}")))
        .collect::<Result<Vec<_>, _>>()?;
    let columns = files.len().clamp(1, COLUMNS);
    let width = (WIDTH / columns).min(PICTURE_WIDTH);

    let (_browser, mut page) = BrowserInstance::launch(browser, true, None, browser_args)?;
    page.set_viewport(format!("{}x200", columns * (width + GAP)).parse()?)?;
    page.evaluate(&format!(
        "document.body.style.cssText = 'margin:0;background:#222;color:#ccc;font:12px sans-serif;\
         display:flex;flex-wrap:wrap;align-items:start;gap:{GAP}px'"
    ))?;
    for ((file, label), bytes) in files.iter().zip(labels(files)).zip(pictures) {
        let label = JsonValue::String(label).to_json_string();
        // Chrome reads the real format from the bytes.
        let src = base64::encode(&bytes);
        page.evaluate(&format!(
            "{ADD_JS}({label}, 'data:image/png;base64,{src}', {width})"
        ))
        .map_err(|e| format!("'{file}' is not a picture Chrome can read: {e}"))?;
    }
    let height = page.evaluate("document.documentElement.scrollHeight")?;
    if height.as_f64().is_some_and(|h| h > MAX_HEIGHT) {
        return Err(format!(
            "{} pictures are too tall for one sheet: use fewer",
            files.len()
        ));
    }
    page.capture_screenshot(true, None)
}

/// Each path without its extension and without the folders all of them share,
/// so `before/home.png` and `after/home.png` stay apart.
fn labels(files: &[String]) -> Vec<String> {
    let mut shared = files.first().and_then(|f| Path::new(f).parent());
    while let Some(dir) = shared.filter(|d| !files.iter().all(|f| Path::new(f).starts_with(d))) {
        shared = dir.parent();
    }
    files
        .iter()
        .map(|f| {
            let path = Path::new(f);
            let own = shared.and_then(|d| path.strip_prefix(d).ok());
            own.unwrap_or(path).with_extension("").display().to_string()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::labels;

    #[test]
    fn a_label_drops_what_every_path_shares() {
        let of =
            |files: &[&str]| labels(&files.iter().map(ToString::to_string).collect::<Vec<_>>());
        assert_eq!(of(&["home.png", "cart.jpg"]), ["home", "cart"]);
        assert_eq!(of(&["/t/look/a.png", "/t/look/b.v2.png"]), ["a", "b.v2"]);
        assert_eq!(
            of(&["out/before/home.png", "out/after/home.png"]),
            ["before/home", "after/home"]
        );
        assert_eq!(of(&["/t/a.png", "b.png"]), ["/t/a", "b"]);
    }
}
