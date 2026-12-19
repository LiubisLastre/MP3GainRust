#![no_main]

use std::io::Write;

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(mut file) = tempfile::NamedTempFile::new() else {
        return;
    };
    if file.write_all(data).is_err() {
        return;
    }
    let path = file.path();
    let _ = mp3gain_tags::read_ape_context(path);
    let _ = mp3gain_tags::read_id3_search(path);
    let _ = mp3gain_tags::leading_id3v2_length(path);
});
