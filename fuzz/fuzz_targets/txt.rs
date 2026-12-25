#![no_main]

use libfuzzer_sys::fuzz_target;
use r3panel::txt;

fuzz_target!(|data: &[u8]| {
    let Ok(input) = std::str::from_utf8(data) else {
        return;
    };
    let records = txt::parse_txt_records(input);
    assert!(records.len() <= txt::MAX_RECORDS);
    for record in &records {
        assert!(record.len() <= txt::MAX_RECORD);
    }
    let expected = "r3panel-verify=abc";
    if txt::txt_matches(input, expected) {
        assert!(records.iter().any(|record| record == expected));
    }
    let _ = txt::txt_matches(input, "");
});
