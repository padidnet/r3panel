#![no_main]

use libfuzzer_sys::fuzz_target;
use r3panel::config::Config;

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    if let Ok(config) = Config::parse(text) {
        assert!(config.state_dir.is_absolute());
        assert!(config.tenant_root.is_absolute());
        assert!(config.run_dir.is_absolute());
        assert!(config.nginx_map.is_absolute());
    }
});
