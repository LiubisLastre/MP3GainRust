#![no_main]

use libfuzzer_sys::fuzz_target;
use mp3gain_core::{EditOptions, GainChange, ParseOptions};
use mp3gain_mp3::edit_mp3_stream;

fuzz_target!(|data: &[u8]| {
    let mut output = Vec::new();
    let _ = edit_mp3_stream(
        data,
        &mut output,
        GainChange::uniform(5),
        EditOptions::default(),
        ParseOptions::default(),
    );
});
