#![no_main]

use libfuzzer_sys::fuzz_target;
use r3panel::domains;

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    if let Ok(host) = domains::normalize(text) {
        assert_eq!(domains::normalize(&host), Ok(host.clone()));
        assert!(host.is_ascii());
        assert!(!host.ends_with('.'));
        assert!(host.contains('.'));
    }
});
