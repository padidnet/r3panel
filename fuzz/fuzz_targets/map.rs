#![no_main]

use libfuzzer_sys::fuzz_target;
use r3panel::{config::Config, map, names};

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    let config = Config::default();
    let socket = names::socket(&config.run_dir, "shop")
        .display()
        .to_string();
    let mut rows = Vec::new();
    for host in text.lines().take(64) {
        rows.push((
            host.to_string(),
            "shop".to_string(),
            "public_html".to_string(),
            socket.clone(),
            0,
        ));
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
