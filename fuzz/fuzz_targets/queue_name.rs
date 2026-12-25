#![no_main]

use libfuzzer_sys::fuzz_target;
use r3panel::{hosting, queue};

fuzz_target!(|data: &[u8]| {
    let Ok(name) = std::str::from_utf8(data) else {
        return;
    };
    if let Some(id) = queue::request_id(name) {
        assert!(hosting::validate_id(id).is_ok());
    }
});
