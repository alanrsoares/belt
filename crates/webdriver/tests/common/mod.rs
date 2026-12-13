//! Helpers shared by the integration tests that drive a real headless browser.

use webdriver::browser::BrowserInstance;
use webdriver::cdp::CdpSession;

pub(crate) fn launch() -> Option<(BrowserInstance, CdpSession)> {
    if !webdriver::browser::test_browser_available().unwrap() {
        return None;
    }
    Some(BrowserInstance::launch(None, true, None, &[]).unwrap())
}

/// `http://127.0.0.1:<port>/`, answering every request with `body` as HTML.
pub(crate) fn serve(body: &'static str) -> String {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        // One thread per connection: Chrome on Windows preconnects sockets
        // it may never use, and a blocking read on one stalls the rest.
        for mut sock in listener.incoming().flatten() {
            std::thread::spawn(move || {
                let _ = sock.read(&mut [0u8; 2048]);
                let _ = sock.write_all(
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    )
                    .as_bytes(),
                );
            });
        }
    });
    url
}

pub(crate) fn eval(cdp: &mut CdpSession, js: &str) -> String {
    cdp.evaluate(js).unwrap().to_json_string()
}
