//! Verificación de los golden baselines de la Fase 2 contra las librerías.

use std::fs;
use std::path::{Path, PathBuf};

fn repo_root() -> PathBuf {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    fs::canonicalize(manifest_dir.join("../..")).expect("repo root")
}

#[test]
fn phase2_golden_baselines_match_libraries() {
    let root = repo_root();
    mp3gain_harness::verify_phase2_golden(&root.join("tests/corpus"), &root.join("tests/golden"))
        .expect("golden de la Fase 2");
}
