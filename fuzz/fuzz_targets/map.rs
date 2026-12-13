#![no_main]

use libfuzzer_sys::fuzz_target;
use r3panel::config::Config;
use r3panel::map;

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    let config = Config::default();
    let mut rows = Vec::new();
    for (index, host) in text.split('\n').take(64).enumerate() {
        rows.push((host.to_string(), 30_000 + index as i64));
    }
    if let Ok(rendered) = map::render_checked(&rows, &config) {
        assert!(rendered.starts_with("# generated"));
        for line in rendered.lines() {
            let line = line.trim_start();
            assert!(!line.starts_with("listen "));
            assert!(!line.starts_with("proxy_pass"));
        }
    }
});
