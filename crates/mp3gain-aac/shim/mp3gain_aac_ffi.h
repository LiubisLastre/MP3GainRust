#ifndef MP3GAIN_AAC_FFI_H
#define MP3GAIN_AAC_FFI_H

/*
 * ABI C del shim de mp3gain-aac sobre FAAD2 2.7 y mp4v2 r355.
 *
 * Todas las funciones son síncronas y no reentrantes: el crate Rust las
 * serializa con un mutex porque las copias modificadas de decoder.c/syntax.c
 * de AACGain usan el estado global `theGainData`.
 */

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef enum mp3gain_aac_status {
    MP3GAIN_AAC_OK = 0,
    MP3GAIN_AAC_ERR_INVALID_ARG = 1,
    MP3GAIN_AAC_ERR_IO = 2,
    MP3GAIN_AAC_ERR_NOT_MP4 = 3,
    MP3GAIN_AAC_ERR_DRM = 4,
    MP3GAIN_AAC_ERR_ALAC = 5,
    MP3GAIN_AAC_ERR_HE_AAC = 6,
    MP3GAIN_AAC_ERR_MULTI_AUDIO = 7,
    MP3GAIN_AAC_ERR_NO_SAMPLES = 8,
    MP3GAIN_AAC_ERR_FORMAT = 9,
    MP3GAIN_AAC_ERR_DECODE = 10,
    MP3GAIN_AAC_ERR_WRAP = 11,
    MP3GAIN_AAC_ERR_CHANNEL = 12,
    MP3GAIN_AAC_ERR_TAG = 13,
    MP3GAIN_AAC_ERR_CONTAINER = 14,
    MP3GAIN_AAC_ERR_CANCELLED = 15,
    MP3GAIN_AAC_ERR_INTERNAL = 16
} mp3gain_aac_status;

#define MP3GAIN_AAC_TAG_TRACK_GAIN (1u << 0)
#define MP3GAIN_AAC_TAG_ALBUM_GAIN (1u << 1)
#define MP3GAIN_AAC_TAG_TRACK_PEAK (1u << 2)
#define MP3GAIN_AAC_TAG_ALBUM_PEAK (1u << 3)
#define MP3GAIN_AAC_TAG_TRACK_MINMAX (1u << 4)
#define MP3GAIN_AAC_TAG_ALBUM_MINMAX (1u << 5)
#define MP3GAIN_AAC_TAG_UNDO (1u << 6)
#define MP3GAIN_AAC_TAG_ALL 0x7fu

typedef struct mp3gain_aac_probe_info {
    uint32_t sample_rate;
    /* Canales reales del track según el contenedor (1 mono, 2 estéreo, 6 5.1). */
    uint32_t channels;
    /* Canales del PCM que entrega FAAD2 (mono puede upmixearse a 2 por PS). */
    uint32_t decode_channels;
    uint64_t sample_count;
} mp3gain_aac_probe_info;

typedef struct mp3gain_aac_scan_info {
    uint32_t sample_rate;
    uint32_t channels;
    uint32_t decode_channels;
    uint64_t sample_count;
    uint64_t decoded_frames;
    uint8_t min_gain;
    uint8_t max_gain;
} mp3gain_aac_scan_info;

typedef struct mp3gain_aac_tags {
    int32_t has_track_gain;
    double track_gain;
    int32_t has_album_gain;
    double album_gain;
    int32_t has_track_peak;
    double track_peak;
    int32_t has_album_peak;
    double album_peak;
    int32_t has_track_minmax;
    int32_t track_minmax_min;
    int32_t track_minmax_max;
    int32_t has_album_minmax;
    int32_t album_minmax_min;
    int32_t album_minmax_max;
    int32_t has_undo;
    int32_t undo_left;
    int32_t undo_right;
} mp3gain_aac_tags;

typedef struct mp3gain_aac_tag_updates {
    uint32_t set_mask;
    double track_gain;
    double album_gain;
    double track_peak;
    double album_peak;
    int32_t track_minmax_min;
    int32_t track_minmax_max;
    int32_t album_minmax_min;
    int32_t album_minmax_max;
    int32_t undo_left;
    int32_t undo_right;
} mp3gain_aac_tag_updates;

typedef struct mp3gain_aac_apply_info {
    /* Campos global_gain modificados (0 si solo se tocaron etiquetas). */
    uint32_t modified_fields;
    /* Menor/mayor global_gain no nulo resultante si modified_fields > 0. */
    uint8_t min_gain;
    uint8_t max_gain;
} mp3gain_aac_apply_info;

/* Devuelve 0 para continuar; distinto de 0 para cancelar. */
typedef int32_t (*mp3gain_aac_progress_cb)(void* user, uint32_t percent);

/* samples es PCM intercalado en double, en el formato de salida de FAAD2
 * (amplitud normalizada, como FAAD_FMT_DOUBLE). Devuelve 0 para continuar. */
typedef int32_t (*mp3gain_aac_pcm_cb)(void* user,
                                      const double* samples,
                                      uint32_t sample_count,
                                      uint32_t channels);

int32_t mp3gain_aac_probe(const char* path,
                          mp3gain_aac_probe_info* out_info,
                          char* err,
                          size_t err_len);

int32_t mp3gain_aac_analyze(const char* path,
                            mp3gain_aac_progress_cb progress,
                            void* progress_user,
                            mp3gain_aac_pcm_cb pcm,
                            void* pcm_user,
                            mp3gain_aac_scan_info* out_scan,
                            char* err,
                            size_t err_len);

int32_t mp3gain_aac_read_tags(const char* path,
                              mp3gain_aac_tags* out_tags,
                              char* err,
                              size_t err_len);

/* Huella estable de los metadatos `ilst` no gestionados por MP3Gain (todo lo
 * que no sea una de las siete claves ReplayGain). Permite verificar que una
 * edición no alteró metadatos desconocidos. */
int32_t mp3gain_aac_metadata_fingerprint(const char* path,
                                         uint64_t* out_hash,
                                         char* err,
                                         size_t err_len);

/* `input_path` es la copia de trabajo (se modifica con MP4Modify) y
 * `output_path` el temporal final producido por MP4Optimize. El llamador
 * valida y renombra atómicamente. `out_info` puede ser NULL. */
int32_t mp3gain_aac_apply(const char* input_path,
                          const char* output_path,
                          int32_t left_gain,
                          int32_t right_gain,
                          const mp3gain_aac_tag_updates* updates,
                          uint32_t clear_mask,
                          mp3gain_aac_apply_info* out_info,
                          mp3gain_aac_progress_cb progress,
                          void* progress_user,
                          char* err,
                          size_t err_len);

#ifdef __cplusplus
}
#endif

#endif /* MP3GAIN_AAC_FFI_H */
