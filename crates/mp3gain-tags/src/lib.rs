//! Lectura y escritura de etiquetas APE, ID3v2, ID3v1 y Lyrics3v2.
//!
//! Implementación propia fiel a `apetag.c` e `id3tag.c` de MP3Gain 1.6.2, con
//! escritura compatible byte a byte con el legado.

#![forbid(unsafe_code)]

pub mod ape;
pub mod file;
pub mod id3;
pub mod info;

pub use ape::{ApeTag, build_ape_tag};
pub use file::{
    ApeFileContext, build_trailing_bytes, read_ape_context, read_ape_context_from_file,
    rewrite_trailing_in_place,
};
pub use id3::{
    Id3BuildOutcome, Id3Frame, Id3Tag, build_id3_tag, decode_gain_info, leading_id3v2_length,
    read_id3_search, tag_has_gain_frames,
};
pub use info::ReplayGainInfo;
