#![no_main]

use libfuzzer_sys::fuzz_target;
use r3panel::{config::Config, map};

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    let config = Config::default();
    let mut rows = Vec::new();
    for host in text.lines().take(64) {
        rows.push(map::MapRow {
            host: host.to_string(),
            uid: 30_000,
            username: "shop".to_string(),
            kind: "static".to_string(),
            web_path: "public_html".to_string(),
            socket: String::new(),
            proxy: String::new(),
            spa: false,
            php_value: String::new(),
            rate: 0,
            https_redirect: false,
        });
    }
    if let Ok(rendered) = map::render_checked(&rows, &[], &[], &config) {
        assert!(rendered.starts_with("# generated"));
        for line in rendered.lines() {
            let line = line.trim_start();
            assert!(!line.starts_with("listen "));
            assert!(!line.starts_with("proxy_pass"));
        }
    }
});
