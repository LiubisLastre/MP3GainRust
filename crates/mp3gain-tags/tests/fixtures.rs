//! Pruebas de lectura/escritura sobre los fixtures sintéticos de etiquetas.

use std::path::{Path, PathBuf};

use mp3gain_tags::{
    ReplayGainInfo, build_ape_tag, build_id3_tag, build_trailing_bytes, decode_gain_info,
    leading_id3v2_length, read_ape_context, read_id3_search,
};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/corpus/fixtures")
        .join(name)
}

#[test]
fn reads_id3v22_upgraded_frames_and_gain() {
    let path = fixture("id3v22_stereo_44100.mp3");
    let tag = read_id3_search(&path).expect("search").expect("tag");
    assert_eq!(tag.version, 0x0200);
    let ids: Vec<[u8; 4]> = tag.frames.iter().map(|frame| frame.id).collect();
    assert!(ids.contains(b"TIT2"));
    assert!(ids.contains(b"TDRC"));
    assert!(ids.contains(b"TXXX"));
    let mut info = ReplayGainInfo::default();
    decode_gain_info(&tag, &mut info);
    assert!((info.track_gain + 2.5).abs() < 1e-9);
    assert!((info.track_peak - 0.5).abs() < 1e-9);
    assert_eq!(info.min_gain, 100);
    assert_eq!(info.max_gain, 120);
    assert_eq!(info.undo_left, 2);
    assert_eq!(info.undo_right, 2);
    assert!(!info.undo_wrap);
    assert_eq!(leading_id3v2_length(&path).expect("len"), tag.length);
}

#[test]
fn reads_id3v23_and_converts_tyer() {
    let path = fixture("id3v23_stereo_44100.mp3");
    let tag = read_id3_search(&path).expect("search").expect("tag");
    assert_eq!(tag.version, 0x0300);
    let ids: Vec<[u8; 4]> = tag.frames.iter().map(|frame| frame.id).collect();
    assert!(ids.contains(b"TIT2"));
    assert!(ids.contains(b"TDRC"));
    assert!(!ids.contains(b"TYER"));
    let mut info = ReplayGainInfo::default();
    decode_gain_info(&tag, &mut info);
    assert!((info.track_gain + 2.0).abs() < 1e-9);
    assert!((info.album_gain + 1.25).abs() < 1e-9);
}

#[test]
fn reads_appended_id3v24_with_footer() {
    let path = fixture("id3v24_end_stereo_44100.mp3");
    let tag = read_id3_search(&path).expect("search").expect("tag");
    assert_eq!(tag.version, 0x0400);
    assert!(tag.offset > 0, "la etiqueta debe estar al final");
    let mut info = ReplayGainInfo::default();
    decode_gain_info(&tag, &mut info);
    assert!((info.track_gain + 4.0).abs() < 1e-9);
    assert_eq!(leading_id3v2_length(&path).expect("len"), 0);
}

#[test]
fn reads_ape_v1_without_header_and_rewrites_with_header() {
    let path = fixture("ape_v1_no_header_stereo_44100.mp3");
    let context = read_ape_context(&path).expect("context");
    assert!((context.info.track_gain + 3.456789).abs() < 1e-9);
    assert_eq!(context.info.min_gain, 90);
    assert_eq!(context.info.max_gain, 140);
    let ape = context.ape.as_ref().expect("ape");
    assert!(ape.header().is_none());
    assert_eq!(ape.other_field_count(), 1);
    let rebuilt = build_ape_tag(&context.info, Some(ape));
    assert_eq!(&rebuilt[0..8], b"APETAGEX");
    assert!(rebuilt.len() > 64);
    let footer_start = rebuilt.len() - 32;
    assert_eq!(&rebuilt[footer_start..footer_start + 8], b"APETAGEX");
    assert_ne!(
        u32::from_le_bytes([
            rebuilt[footer_start + 20],
            rebuilt[footer_start + 21],
            rebuilt[footer_start + 22],
            rebuilt[footer_start + 23],
        ]) & (1 << 31),
        0
    );
}

#[test]
fn preserves_lyrics3v2_and_id3v1_when_rewriting_ape() {
    let path = fixture("lyrics3_id3v1_stereo_44100.mp3");
    let context = read_ape_context(&path).expect("context");
    assert!(context.ape.is_none());
    let lyrics3 = context.lyrics3.as_ref().expect("lyrics3");
    assert_eq!(&lyrics3[0..11], b"LYRICSBEGIN");
    assert!(context.id3v1.is_some());
    assert_eq!(context.tag_offset, 50_040);
    let trailing = build_trailing_bytes(&ReplayGainInfo::default(), &context);
    assert_eq!(trailing, *lyrics3);

    let info = ReplayGainInfo {
        have_undo: true,
        undo_left: -5,
        undo_right: -5,
        ..ReplayGainInfo::default()
    };
    let trailing = build_trailing_bytes(&info, &context);
    assert_eq!(&trailing[0..8], b"APETAGEX");
    assert!(trailing.ends_with(lyrics3));
}

#[test]
fn writes_v24_tag_with_unknown_frames_preserved() {
    let path = fixture("id3v23_stereo_44100.mp3");
    let tag = read_id3_search(&path).expect("search").expect("tag");
    let mut info = ReplayGainInfo::default();
    decode_gain_info(&tag, &mut info);
    info.have_undo = true;
    info.undo_left = 3;
    info.undo_right = 3;
    let outcome = build_id3_tag(&info, Some(&tag)).expect("build");
    let mp3gain_tags::Id3BuildOutcome::Rewrite(bytes) = outcome else {
        panic!("se esperaba reescritura");
    };
    assert_eq!(bytes.len() % 2048, 0);
    let dir = tempfile::tempdir().expect("tempdir");
    let out = dir.path().join("tag.mp3");
    std::fs::write(&out, &bytes).expect("write");
    let parsed = read_id3_search(&out).expect("search").expect("tag");
    assert_eq!(parsed.version, 0x0400);
    let ids: Vec<[u8; 4]> = parsed.frames.iter().map(|frame| frame.id).collect();
    assert!(ids.contains(b"TIT2"));
    assert!(ids.contains(b"TDRC"));
}
