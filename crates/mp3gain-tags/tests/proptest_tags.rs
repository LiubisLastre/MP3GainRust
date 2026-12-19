//! Property tests para parsers y constructores de etiquetas.

use proptest::prelude::*;

use mp3gain_tags::{
    ReplayGainInfo, build_ape_tag, build_id3_tag, leading_id3v2_length, read_ape_context,
    read_id3_search,
};

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]

    #[test]
    fn arbitrary_bytes_never_panic_in_tag_readers(data in proptest::collection::vec(any::<u8>(), 0..512)) {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("arbitrary.bin");
        std::fs::write(&path, &data).expect("write");
        let _ = read_ape_context(&path);
        let _ = read_id3_search(&path);
        let _ = leading_id3v2_length(&path);
    }

    #[test]
    fn arbitrary_info_builds_without_panic(
        gains in proptest::collection::vec(any::<f64>(), 4),
        peaks in proptest::collection::vec(any::<f64>(), 4),
        ints in proptest::collection::vec(any::<i32>(), 4),
        flags in proptest::collection::vec(any::<bool>(), 8),
    ) {
        let info = ReplayGainInfo {
            have_track_gain: flags[0],
            track_gain: gains[0],
            have_track_peak: flags[1],
            track_peak: peaks[0],
            have_album_gain: flags[2],
            album_gain: gains[1],
            have_album_peak: flags[3],
            album_peak: peaks[1],
            have_min_max: flags[4],
            min_gain: ints[0],
            max_gain: ints[1],
            have_album_min_max: flags[5],
            album_min_gain: ints[2],
            album_max_gain: ints[3],
            have_undo: flags[6],
            undo_left: ints[0],
            undo_right: ints[1],
            undo_wrap: flags[7],
        };
        let ape = build_ape_tag(&info, None);
        let id3 = build_id3_tag(&info, None);
        prop_assert!(ape.len() <= 1024 * 1024);
        if let Ok(mp3gain_tags::Id3BuildOutcome::Rewrite(tag)) = id3 {
            prop_assert_eq!(tag.len() % 2048, 0);
        }
    }
}
