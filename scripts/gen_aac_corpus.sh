#!/usr/bin/env bash
# Genera el corpus AAC/MP4 a partir de los WAV sintéticos deterministas.
#
# Requisitos:
#   - FFmpeg con el codificador AAC nativo (probado con FFmpeg 6.1.1 de Ubuntu 24.04)
#   - Rust/cargo (salvo que se indique WAV_DIR con WAV ya generados)
#
# Uso:
#   scripts/gen_aac_corpus.sh
#
# Variables opcionales:
#   FFMPEG=/ruta/ffmpeg   binario de FFmpeg (por defecto ffmpeg)
#   WAV_DIR=/ruta/wavs    usa WAV ya generados en vez de ejecutar el harness
#
# Los archivos se escriben en tests/corpus/aac. Las pruebas normales usan los
# archivos versionados y no requieren ejecutar este script.

set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
ffmpeg_bin="${FFMPEG:-ffmpeg}"
out_dir="$root/tests/corpus/aac"

if ! command -v "$ffmpeg_bin" >/dev/null 2>&1; then
  echo "error: no se encontró $ffmpeg_bin; instala ffmpeg" >&2
  exit 1
fi

mkdir -p "$out_dir"
tmp_dir="$(mktemp -d)"
cleanup() {
  rm -rf "$tmp_dir"
}
trap cleanup EXIT

if [ -n "${WAV_DIR:-}" ]; then
  if [ ! -d "$WAV_DIR" ]; then
    echo "error: WAV_DIR no es un directorio: $WAV_DIR" >&2
    exit 1
  fi
  wav_dir="$WAV_DIR"
else
  wav_dir="$tmp_dir/wav"
  (
    cd "$root"
    cargo run --quiet -p mp3gain-harness -- generate-wav "$wav_dir"
  )
fi

ff() {
  "$ffmpeg_bin" -hide_banner -loglevel error -y "$@"
}

# AAC-LC en contenedor MP4: estéreo/mono, 44.1/48 kHz, CBR y VBR nativo.
ff -i "$wav_dir/tone_44100_stereo.wav" -c:a aac -b:a 128k \
  "$out_dir/aac_stereo_44100_lc_128k.m4a"
ff -i "$wav_dir/tone_44100_stereo.wav" -c:a aac -b:a 128k -movflags +faststart \
  "$out_dir/aac_stereo_44100_lc_128k_faststart.m4a"
ff -i "$wav_dir/tone_44100_stereo.wav" -c:a aac -q:a 3 \
  "$out_dir/aac_stereo_44100_vbr_q3.m4a"
ff -i "$wav_dir/tone_48000_stereo.wav" -c:a aac -b:a 192k \
  "$out_dir/aac_stereo_48000_lc_192k.m4a"
ff -i "$wav_dir/tone_44100_mono.wav" -c:a aac -b:a 64k \
  "$out_dir/aac_mono_44100_lc_64k.m4a"
ff -i "$wav_dir/noise_44100_stereo.wav" -c:a aac -b:a 128k \
  "$out_dir/aac_stereo_44100_noise_128k.m4a"

# 5.1 (6 canales) para probar el mapeo de canales del análisis.
ff -i "$wav_dir/tone_44100_5_1.wav" -c:a aac -b:a 256k \
  "$out_dir/aac_5_1_44100_lc_256k.m4a"

# Metadatos iTunes existentes (título/artista/álbum/fecha) y carátula adjunta.
ff -i "$wav_dir/tone_44100_stereo.wav" \
  -f lavfi -i "color=c=red:s=16x16:d=1" \
  -map 0:a -map 1:v -c:a aac -b:a 128k -c:v png -disposition:v:0 attached_pic \
  -metadata title="AAC Corpus" -metadata artist="MP3Gain Tests" \
  -metadata album="Synthetic AAC" -metadata date=2026 \
  "$out_dir/aac_stereo_44100_metadata.m4a"

# Vídeo con un único track de audio: AACGain lo acepta.
ff -f lavfi -i "color=c=black:s=32x32:r=1:d=2" \
  -i "$wav_dir/tone_44100_stereo.wav" \
  -map 0:v -map 1:a -c:v mpeg4 -c:a aac -b:a 128k -shortest \
  "$out_dir/video_with_audio.mp4"

# Fixtures de rechazo.
ff -i "$wav_dir/tone_44100_stereo.wav" -c:a alac \
  "$out_dir/alac_stereo_44100.m4a"
ff -i "$wav_dir/tone_44100_stereo.wav" -i "$wav_dir/tone_44100_mono.wav" \
  -map 0:a -map 1:a -c:a aac -b:a 128k \
  "$out_dir/multi_audio.m4a"
head -c 1024 "$out_dir/aac_stereo_44100_lc_128k.m4a" > "$out_dir/truncated.m4a"
printf 'MP3Gain AAC corpus: estos bytes no forman un archivo MP4.\n' > "$out_dir/not_mp4.bin"
cp "$out_dir/aac_stereo_44100_lc_128k.m4a" "$out_dir/drm_fake.m4p"
cp "$out_dir/aac_stereo_44100_lc_128k.m4a" \
  "$out_dir/unicode_canción_ñandú_日本語.m4a"

version_line="$("$ffmpeg_bin" -version 2>&1 | head -n 1)"
{
  echo "encoder=$version_line"
  echo "generator=scripts/gen_aac_corpus.sh"
  echo "source_wav=WAV PCM 16-bit generados por mp3gain-harness generate-wav"
  echo "settings=aac nativo; CBR 128k/192k/64k/256k y VBR -q:a 3; M4A sin faststart salvo aac_stereo_44100_lc_128k_faststart.m4a"
  echo "metadata=title/artist/album/date y carátula PNG 16x16 adjunta"
  echo "reject_fixtures=alac_stereo_44100.m4a, multi_audio.m4a, truncated.m4a, not_mp4.bin, drm_fake.m4p"
} > "$out_dir/ENCODER.txt"

echo "Corpus AAC generado en $out_dir"
ls -l "$out_dir"/*.m4a "$out_dir"/*.mp4 "$out_dir"/*.m4p "$out_dir"/*.bin 2>/dev/null || true
