#![no_main]

use libfuzzer_sys::fuzz_target;
use mp3gain_core::ParseOptions;
use mp3gain_mp3::{ChunkSink, FrameRef, scan_mp3};

struct Sink;

impl ChunkSink for Sink {
    fn raw(&mut self, _bytes: &[u8]) -> mp3gain_core::Result<()> {
        Ok(())
    }

    fn frame(&mut self, _frame: FrameRef<'_>) -> mp3gain_core::Result<()> {
        Ok(())
    }
}

fuzz_target!(|data: &[u8]| {
    let mut sink = Sink;
    let _ = scan_mp3(data, ParseOptions::default(), &mut sink);
});
