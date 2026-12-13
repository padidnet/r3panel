#![no_main]

use libfuzzer_sys::fuzz_target;
use r3panel::{queue, tenants};

fuzz_target!(|data: &[u8]| {
    let Ok(name) = std::str::from_utf8(data) else {
        return;
    };
    if let Some(id) = queue::request_id(name) {
        assert!(tenants::validate_id(id).is_ok());
    }
});
