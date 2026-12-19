//! Property tests para el parser y el editor de MP3.

use std::io::Cursor;

use mp3gain_core::{EditOptions, GainChange, ParseOptions};
use mp3gain_mp3::{ChunkSink, FrameRef, edit_mp3_stream, scan_mp3};
use proptest::prelude::*;

struct NullSink;

impl ChunkSink for NullSink {
    fn raw(&mut self, _bytes: &[u8]) -> mp3gain_core::Result<()> {
        Ok(())
    }

    fn frame(&mut self, _frame: FrameRef<'_>) -> mp3gain_core::Result<()> {
        Ok(())
    }
}

struct SpanSink {
    spans: Vec<(usize, usize)>,
}

impl ChunkSink for SpanSink {
    fn raw(&mut self, _bytes: &[u8]) -> mp3gain_core::Result<()> {
        Ok(())
    }

    fn frame(&mut self, frame: FrameRef<'_>) -> mp3gain_core::Result<()> {
        let (spans, count) = frame.header.gain_byte_spans();
        let base = usize::try_from(frame.offset).unwrap_or(usize::MAX);
        for &(start, end) in &spans[..count] {
            self.spans.push((base + start, base + end));
        }
        Ok(())
    }
}

const BASE_FIXTURE: &[u8] =
    include_bytes!("../../../tests/corpus/fixtures/cbr_128_stereo_44100.mp3");

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn arbitrary_bytes_never_panic_on_scan(data in prop::collection::vec(any::<u8>(), 0..2048)) {
        let mut sink = NullSink;
        let _ = scan_mp3(Cursor::new(&data), ParseOptions::default(), &mut sink);
    }

    #[test]
    fn arbitrary_bytes_never_panic_on_edit(
        data in prop::collection::vec(any::<u8>(), 0..2048),
        change in -50i32..50,
        wrap in any::<bool>(),
    ) {
        let mut output = Vec::new();
        let _ = edit_mp3_stream(
            Cursor::new(&data),
            &mut output,
            GainChange::uniform(change),
            EditOptions { wrap, preserve_timestamps: false },
            ParseOptions::default(),
        );
    }

    #[test]
    fn editing_fixture_only_changes_gain_spans(
        change in (-50i32..50).prop_filter("no nulo", |value| *value != 0),
        wrap in any::<bool>(),
    ) {
        let mut output = Vec::new();
        let report = edit_mp3_stream(
            Cursor::new(BASE_FIXTURE),
            &mut output,
            GainChange::uniform(change),
            EditOptions { wrap, preserve_timestamps: false },
            ParseOptions::default(),
        ).expect("edición del fixture");
        prop_assert_eq!(report.frames, 120);
        prop_assert_eq!(output.len(), BASE_FIXTURE.len());

        let mut spans = SpanSink { spans: Vec::new() };
        scan_mp3(Cursor::new(BASE_FIXTURE), ParseOptions::default(), &mut spans)
            .expect("escaneo");
        for (offset, (before, after)) in BASE_FIXTURE.iter().zip(output.iter()).enumerate() {
            if before != after {
                prop_assert!(
                    spans.spans.iter().any(|&(start, end)| offset >= start && offset < end),
                    "diferencia fuera de global_gain en el byte {}",
                    offset
                );
            }
        }
    }
}
