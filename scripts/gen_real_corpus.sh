#!/usr/bin/env bash
# Genera el corpus real de MP3 a partir de WAV sintéticos deterministas.
#
# Requisitos:
#   - Rust/cargo (compila y ejecuta mp3gain-harness)
#   - LAME 3.100 (probado con la versión de Debian bookworm)
#
# Uso:
#   scripts/gen_real_corpus.sh
#
# Los archivos se escriben en tests/corpus/real. Las pruebas normales usan los
# archivos versionados y no requieren ejecutar este script.

set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
lame_bin="${LAME:-lame}"
out_dir="$root/tests/corpus/real"

if ! command -v "$lame_bin" >/dev/null 2>&1; then
  echo "error: no se encontró $lame_bin; instala lame 3.100" >&2
  exit 1
fi

mkdir -p "$out_dir"
wav_dir="$(mktemp -d)"
cleanup() {
  rm -rf "$wav_dir"
}
trap cleanup EXIT

(
  cd "$root"
  cargo run --quiet -p mp3gain-harness -- generate-wav "$wav_dir"
)

run_lame() {
  "$lame_bin" --silent "$@"
}

# MPEG 1 (44.1/48 kHz), CBR y VBR, mono/estéreo/joint stereo.
run_lame -b 128 -m s "$wav_dir/tone_44100_stereo.wav" \
  "$out_dir/mpeg1_44100_stereo_cbr_128.mp3"
run_lame -b 128 -m s "$wav_dir/tone_48000_stereo.wav" \
  "$out_dir/mpeg1_48000_stereo_cbr_128.mp3"
run_lame -b 64 -m m "$wav_dir/tone_44100_mono.wav" \
  "$out_dir/mpeg1_44100_mono_cbr_64.mp3"
run_lame -V 2 -m j "$wav_dir/tone_44100_stereo.wav" \
  "$out_dir/mpeg1_44100_stereo_vbr_q2.mp3"

# MPEG 2 (22.05/24 kHz).
run_lame -b 64 -m s "$wav_dir/tone_22050_stereo.wav" \
  "$out_dir/mpeg2_22050_stereo_cbr_64.mp3"
run_lame -b 48 -m m "$wav_dir/tone_24000_mono.wav" \
  "$out_dir/mpeg2_24000_mono_cbr_48.mp3"

# MPEG 2.5 (11.025/8 kHz).
run_lame -b 32 -m s "$wav_dir/tone_11025_stereo.wav" \
  "$out_dir/mpeg25_11025_stereo_cbr_32.mp3"
run_lame -b 16 -m m "$wav_dir/tone_8000_mono.wav" \
  "$out_dir/mpeg25_8000_mono_cbr_16.mp3"

# Etiquetas ID3: LAME 3.100 escribe ID3v2.3 e ID3v1.
run_lame -b 128 -m s --add-id3v2 \
  --tt "Real Corpus Tone" --ta "MP3Gain Tests" --tl "Synthetic" --ty 2026 --tn 1 \
  "$wav_dir/tone_44100_stereo.wav" \
  "$out_dir/mpeg1_44100_stereo_id3v23_id3v1.mp3"
run_lame -b 128 -m s --id3v2-only \
  --tt "Real Corpus Tone" --ta "MP3Gain Tests" --tl "Synthetic" --ty 2026 --tn 2 \
  "$wav_dir/tone_44100_stereo.wav" \
  "$out_dir/mpeg1_44100_stereo_id3v23_only.mp3"
run_lame -b 128 -m s --id3v1-only \
  --tt "Real Corpus Tone" --ta "MP3Gain Tests" --tl "Synthetic" --ty 2026 \
  "$wav_dir/tone_44100_stereo.wav" \
  "$out_dir/mpeg1_44100_stereo_id3v1_only.mp3"

# Contenido más variado para análisis ReplayGain.
run_lame -V 4 -m j "$wav_dir/noise_44100_stereo.wav" \
  "$out_dir/mpeg1_44100_stereo_noise_vbr_q4.mp3"
# LAME remuestrea a 32 kHz con CBR 96 sobre la entrada de 44.1 kHz; se deja
# así para cubrir también MPEG1 a 32 kHz.
run_lame -b 96 -m s "$wav_dir/sweep_44100_stereo.wav" \
  "$out_dir/mpeg1_32000_stereo_sweep_cbr_96.mp3"

version_line="$("$lame_bin" --version 2>&1 | head -n 1)"
{
  echo "encoder=$version_line"
  echo "generator=scripts/gen_real_corpus.sh"
  echo "source_wav=WAV PCM 16-bit generados por mp3gain-harness generate-wav"
} > "$out_dir/ENCODER.txt"

echo "Corpus real generado en $out_dir"
ls -l "$out_dir"/*.mp3
