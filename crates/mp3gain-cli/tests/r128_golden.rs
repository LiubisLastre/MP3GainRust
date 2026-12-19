//! Verificación end-to-end de los golden R128 ejecutando el binario de la CLI.

use std::path::{Path, PathBuf};

use mp3gain_harness::check_r128_golden;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[test]
fn cli_matches_r128_golden_manifest() {
    let binary = PathBuf::from(env!("CARGO_BIN_EXE_mp3gain"));
    let corpus = repo_root().join("tests/corpus");
    let golden = repo_root().join("tests/golden-r128");
    check_r128_golden(&binary, &corpus, &golden).expect("golden R128 de la CLI");
}
