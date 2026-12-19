/*
 * Shim FFI de mp3gain-aac.
 *
 * Reemplaza al aacgain.cpp legado: no llama a exit(), no usa el estado global
 * de aacgain.cpp y valida el contenedor antes de pasar por mp4v2 (que en el
 * legado podía provocar un segfault con archivos truncados). Las copias
 * modificadas de FAAD2 (vendor/aacgain/decoder.c y syntax.c) siguen usando el
 * global `theGainData`; el crate Rust serializa todas las llamadas con un
 * mutex de proceso.
 */

#include "mp3gain_aac_ffi.h"

#include <algorithm>
#include <cerrno>
#include <cstdarg>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <fstream>
#include <new>
#include <string>
#include <vector>

#ifdef _WIN32
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>
#endif

extern "C" {
#include "neaacdec.h"
}
#include "aacgaini.h"
#include "mp4v2/mp4v2.h"
#include "MP4MetaFile.h"

extern "C" {
GainDataPtr theGainData = NULL;
}

namespace {

const uint32_t kTagCount = 7;
const char* const kTagNames[kTagCount] = {
    "replaygain_track_gain",
    "replaygain_album_gain",
    "replaygain_track_peak",
    "replaygain_album_peak",
    "replaygain_track_minmax",
    "replaygain_album_minmax",
    "replaygain_undo"
};

void set_error(char* err, size_t err_len, const char* fmt, ...)
{
    if (!err || err_len == 0) {
        return;
    }
    va_list args;
    va_start(args, fmt);
    vsnprintf(err, err_len, fmt, args);
    va_end(args);
    err[err_len - 1] = '\0';
}

void clear_error(char* err, size_t err_len)
{
    if (err && err_len > 0) {
        err[0] = '\0';
    }
}

void quiet_mp4_log(int, const char*, const char*, ...)
{
}

bool ends_with_ci(const std::string& value, const char* suffix)
{
    const size_t suffix_len = strlen(suffix);
    if (value.size() < suffix_len) {
        return false;
    }
    const size_t start = value.size() - suffix_len;
    for (size_t i = 0; i < suffix_len; ++i) {
        char a = value[start + i];
        char b = suffix[i];
        if (a >= 'A' && a <= 'Z') {
            a = static_cast<char>(a - 'A' + 'a');
        }
        if (b >= 'A' && b <= 'Z') {
            b = static_cast<char>(b - 'A' + 'a');
        }
        if (a != b) {
            return false;
        }
    }
    return true;
}

uint32_t read_be32(const uint8_t* p)
{
    return (static_cast<uint32_t>(p[0]) << 24)
         | (static_cast<uint32_t>(p[1]) << 16)
         | (static_cast<uint32_t>(p[2]) << 8)
         | static_cast<uint32_t>(p[3]);
}

uint64_t read_be64(const uint8_t* p)
{
    return (static_cast<uint64_t>(read_be32(p)) << 32) | read_be32(p + 4);
}

#ifdef _WIN32
std::wstring widen_utf8(const std::string& value, bool* ok)
{
    *ok = false;
    if (value.empty()) {
        return std::wstring();
    }
    const int source_len = static_cast<int>(value.size());
    const int len = MultiByteToWideChar(
        CP_UTF8, MB_ERR_INVALID_CHARS, value.c_str(), source_len, NULL, 0);
    if (len <= 0) {
        return std::wstring();
    }
    std::wstring wide(static_cast<size_t>(len), L'\0');
    if (MultiByteToWideChar(
            CP_UTF8, MB_ERR_INVALID_CHARS, value.c_str(), source_len,
            &wide[0], len) <= 0) {
        return std::wstring();
    }
    *ok = true;
    return wide;
}

std::wstring extended_win32_path(const std::wstring& path)
{
    std::wstring normalized = path;
    for (size_t i = 0; i < normalized.size(); ++i) {
        if (normalized[i] == L'/') {
            normalized[i] = L'\\';
        }
    }
    // Si ya es una ruta extendida (\\?\... o \\.\...), no se prefija de nuevo.
    if (normalized.size() >= 4 && normalized[0] == L'\\' && normalized[1] == L'\\'
        && (normalized[2] == L'?' || normalized[2] == L'.') && normalized[3] == L'\\') {
        return normalized;
    }
    if (normalized.size() >= 3 && normalized[1] == L':' && normalized[2] == L'\\') {
        return L"\\\\?\\" + normalized;
    }
    if (normalized.size() >= 2 && normalized[0] == L'\\' && normalized[1] == L'\\') {
        return L"\\\\?\\UNC\\" + normalized.substr(2);
    }
    return normalized;
}
#endif

bool open_input_stream(std::ifstream& stream, const std::string& path)
{
#ifdef _WIN32
    bool ok = false;
    const std::wstring wide = widen_utf8(path, &ok);
    if (!ok) {
        return false;
    }
    stream.open(wide.c_str(), std::ios::in | std::ios::binary);
    if (!stream.is_open()) {
        const std::wstring extended = extended_win32_path(wide);
        if (extended != wide) {
            stream.clear();
            stream.open(extended.c_str(), std::ios::in | std::ios::binary);
        }
    }
    return stream.is_open();
#else
    stream.open(path.c_str(), std::ios::in | std::ios::binary);
    return stream.is_open();
#endif
}

bool has_direct_child(const std::vector<uint8_t>& payload, const char* wanted)
{
    size_t offset = 0;
    while (offset + 8 <= payload.size()) {
        const uint32_t size32 = read_be32(&payload[offset]);
        const uint8_t* type = &payload[offset + 4];
        uint64_t size = size32;
        size_t header = 8;
        if (size32 == 1) {
            if (offset + 16 > payload.size()) {
                return false;
            }
            size = read_be64(&payload[offset + 8]);
            header = 16;
        } else if (size32 == 0) {
            size = payload.size() - offset;
        }
        if (size < header || offset + static_cast<size_t>(size) > payload.size()) {
            return false;
        }
        if (memcmp(type, wanted, 4) == 0) {
            return true;
        }
        offset += static_cast<size_t>(size);
    }
    return false;
}

int32_t validate_mp4_layout(const std::string& path, std::string& detail)
{
    std::ifstream in;
    if (!open_input_stream(in, path)) {
        detail = "no se pudo abrir el archivo";
        return MP3GAIN_AAC_ERR_IO;
    }
    in.seekg(0, std::ios::end);
    const std::streamoff end_pos = in.tellg();
    if (end_pos < 8) {
        detail = "no es un archivo MP4 valido";
        return MP3GAIN_AAC_ERR_NOT_MP4;
    }
    const uint64_t file_size = static_cast<uint64_t>(end_pos);
    uint8_t magic[8];
    in.seekg(0);
    in.read(reinterpret_cast<char*>(magic), 8);
    if (in.gcount() != 8 || memcmp(magic + 4, "ftyp", 4) != 0) {
        detail = "no es un archivo MP4 valido";
        return MP3GAIN_AAC_ERR_NOT_MP4;
    }
    uint64_t offset = 0;
    bool seen_ftyp = false;
    bool seen_moov = false;
    bool seen_mdat = false;
    while (offset + 8 <= file_size) {
        uint8_t header[16];
        in.seekg(static_cast<std::streamoff>(offset));
        in.read(reinterpret_cast<char*>(header), 8);
        if (in.gcount() != 8) {
            detail = "MP4 truncado";
            return MP3GAIN_AAC_ERR_CONTAINER;
        }
        uint64_t size = read_be32(header);
        const uint8_t* type = header + 4;
        uint64_t header_len = 8;
        if (size == 1) {
            in.read(reinterpret_cast<char*>(header) + 8, 8);
            if (in.gcount() != 8) {
                detail = "MP4 truncado";
                return MP3GAIN_AAC_ERR_CONTAINER;
            }
            size = read_be64(header + 8);
            header_len = 16;
        } else if (size == 0) {
            size = file_size - offset;
        }
        if (size < header_len || offset + size > file_size) {
            detail = "MP4 truncado o caja con tamano invalido";
            return MP3GAIN_AAC_ERR_CONTAINER;
        }
        if (memcmp(type, "ftyp", 4) == 0) {
            seen_ftyp = true;
        } else if (memcmp(type, "moov", 4) == 0) {
            seen_moov = true;
            const uint64_t payload_size = size - header_len;
            if (payload_size > 0 && payload_size <= (64ull << 20)) {
                std::vector<uint8_t> payload(static_cast<size_t>(payload_size));
                in.seekg(static_cast<std::streamoff>(offset + header_len));
                in.read(reinterpret_cast<char*>(payload.data()),
                        static_cast<std::streamsize>(payload.size()));
                if (in.gcount() == static_cast<std::streamsize>(payload.size())
                    && has_direct_child(payload, "mvex")) {
                    detail = "MP4 fragmentado no soportado";
                    return MP3GAIN_AAC_ERR_CONTAINER;
                }
            }
        } else if (memcmp(type, "mdat", 4) == 0) {
            seen_mdat = true;
        }
        offset += size;
    }
    if (!seen_ftyp) {
        detail = "no es un archivo MP4 valido";
        return MP3GAIN_AAC_ERR_NOT_MP4;
    }
    if (!seen_moov || !seen_mdat) {
        detail = "MP4 truncado o incompleto";
        return MP3GAIN_AAC_ERR_CONTAINER;
    }
    if (offset != file_size) {
        detail = "datos sobrantes tras las cajas MP4";
        return MP3GAIN_AAC_ERR_CONTAINER;
    }
    return MP3GAIN_AAC_OK;
}

struct ReadContext {
    MP4FileHandle file;
    MP4TrackId track;
    NeAACDecHandle decoder;
    uint32_t sample_rate;
    uint32_t track_channels;
    uint8_t channels;
    uint32_t sample_count;

    ReadContext()
        : file(NULL)
        , track(MP4_INVALID_TRACK_ID)
        , decoder(NULL)
        , sample_rate(0)
        , track_channels(0)
        , channels(0)
        , sample_count(0)
    {
    }

    ~ReadContext()
    {
        if (decoder) {
            NeAACDecClose(decoder);
        }
        if (file) {
            MP4Close(file);
        }
    }

    ReadContext(const ReadContext&) = delete;
    ReadContext& operator=(const ReadContext&) = delete;
};

void free_fixups(GainData& gd)
{
    GainFixupPtr current = gd.GainHead;
    while (current) {
        GainFixupPtr next = current->next;
        free(current);
        current = next;
    }
    gd.GainHead = NULL;
    gd.GainTail = NULL;
}

struct GainDataGuard {
    GainData gd;

    explicit GainDataGuard(bool analyze_mode)
    {
        memset(&gd, 0, sizeof(gd));
        gd.analyze = analyze_mode ? 1 : 0;
        gd.min_gain = 255;
        gd.max_gain = 0;
        theGainData = &gd;
    }

    ~GainDataGuard()
    {
        free_fixups(gd);
        theGainData = NULL;
    }

    GainDataGuard(const GainDataGuard&) = delete;
    GainDataGuard& operator=(const GainDataGuard&) = delete;
};

int32_t open_read(const char* path, ReadContext& ctx, std::string& detail)
{
    if (ends_with_ci(std::string(path), ".m4p")) {
        detail = "DRM protected file is not supported.";
        return MP3GAIN_AAC_ERR_DRM;
    }
    int32_t rc = validate_mp4_layout(path, detail);
    if (rc != MP3GAIN_AAC_OK) {
        return rc;
    }
    MP4SetLibFunc(quiet_mp4_log);
    ctx.file = MP4Read(path, 0);
    if (!ctx.file) {
        detail = "no se pudo abrir el contenedor MP4";
        return MP3GAIN_AAC_ERR_CONTAINER;
    }
    if (MP4GetNumberOfTracks(ctx.file, MP4_AUDIO_TRACK_TYPE) != 1) {
        detail = "File must contain a single audio track.";
        return MP3GAIN_AAC_ERR_MULTI_AUDIO;
    }
    ctx.track = MP4FindTrackId(ctx.file, 0, MP4_AUDIO_TRACK_TYPE);
    if (ctx.track == MP4_INVALID_TRACK_ID) {
        detail = "File must contain a single audio track.";
        return MP3GAIN_AAC_ERR_MULTI_AUDIO;
    }
    if (MP4HaveTrackAtom(ctx.file, ctx.track, "mdia.minf.stbl.stsd.alac")) {
        detail = "Apple Lossless files are not supported.";
        return MP3GAIN_AAC_ERR_ALAC;
    }
    if (MP4HaveTrackAtom(ctx.file, ctx.track, "mdia.minf.stbl.stsd.drms")) {
        detail = "DRM protected file is not supported.";
        return MP3GAIN_AAC_ERR_DRM;
    }

    uint8_t* es_config = NULL;
    uint32_t es_config_size = 0;
    if (!MP4GetTrackESConfiguration(ctx.file, ctx.track, &es_config, &es_config_size)
        || es_config == NULL || es_config_size == 0) {
        if (es_config) {
            free(es_config);
        }
        detail = "file format not recognized.";
        return MP3GAIN_AAC_ERR_FORMAT;
    }

    ctx.decoder = NeAACDecOpen();
    if (!ctx.decoder) {
        free(es_config);
        detail = "no se pudo crear el decodificador FAAD2";
        return MP3GAIN_AAC_ERR_INTERNAL;
    }
    NeAACDecConfigurationPtr config = NeAACDecGetCurrentConfiguration(ctx.decoder);
    if (!config) {
        free(es_config);
        detail = "no se pudo leer la configuracion de FAAD2";
        return MP3GAIN_AAC_ERR_INTERNAL;
    }
    config->outputFormat = FAAD_FMT_DOUBLE;
    config->downMatrix = 0;
    if (!NeAACDecSetConfiguration(ctx.decoder, config)) {
        free(es_config);
        detail = "no se pudo configurar FAAD2";
        return MP3GAIN_AAC_ERR_INTERNAL;
    }
    unsigned long sample_rate = 0;
    unsigned char channels = 0;
    if (NeAACDecInit2(ctx.decoder, es_config, es_config_size, &sample_rate, &channels) < 0) {
        free(es_config);
        detail = "file format not recognized.";
        return MP3GAIN_AAC_ERR_FORMAT;
    }
    mp4AudioSpecificConfig asc;
    memset(&asc, 0, sizeof(asc));
    if (NeAACDecAudioSpecificConfig(es_config, es_config_size, &asc) >= 0
        && asc.sbr_present_flag == 1) {
        free(es_config);
        detail = "HE_AAC/SBR files are not supported.";
        return MP3GAIN_AAC_ERR_HE_AAC;
    }
    free(es_config);

    ctx.sample_rate = static_cast<uint32_t>(sample_rate);
    ctx.channels = channels;
    const int track_channels = MP4GetTrackAudioChannels(ctx.file, ctx.track);
    ctx.track_channels = track_channels > 0
        ? static_cast<uint32_t>(track_channels)
        : static_cast<uint32_t>(channels);
    const MP4SampleId samples = MP4GetTrackNumberOfSamples(ctx.file, ctx.track);
    if (samples == 0) {
        detail = "No samples found. Reading from MP4 file failed.";
        return MP3GAIN_AAC_ERR_NO_SAMPLES;
    }
    ctx.sample_count = static_cast<uint32_t>(samples);
    return MP3GAIN_AAC_OK;
}

int32_t decode_samples(ReadContext& ctx,
                       GainDataGuard& guard,
                       bool analyze_mode,
                       mp3gain_aac_progress_cb progress,
                       void* progress_user,
                       mp3gain_aac_pcm_cb pcm,
                       void* pcm_user,
                       uint64_t* decoded_frames,
                       std::string& detail)
{
    for (uint32_t sample_id = 1; sample_id <= ctx.sample_count; ++sample_id) {
        uint32_t percent = static_cast<uint32_t>(
            (static_cast<uint64_t>(sample_id) * 100u) / ctx.sample_count);
        if (percent > 100) {
            percent = 100;
        }
        if (progress && progress(progress_user, percent) != 0) {
            detail = "cancelado";
            return MP3GAIN_AAC_ERR_CANCELLED;
        }

        uint8_t* buffer = NULL;
        uint32_t buffer_size = 0;
        if (!MP4ReadSample(ctx.file, ctx.track, sample_id, &buffer, &buffer_size)) {
            detail = "no se pudo leer una muestra del contenedor MP4";
            return MP3GAIN_AAC_ERR_CONTAINER;
        }

        guard.gd.sampleId = sample_id;
        NeAACDecFrameInfo frame_info;
        memset(&frame_info, 0, sizeof(frame_info));
        frame_info.error = 0;
        void* sample_buffer = aacgainDecode(
            ctx.decoder, &frame_info, buffer, buffer_size);
        if (buffer) {
            free(buffer);
        }

        if (frame_info.error > 0 && frame_info.error != 4) {
            char msg[64];
            snprintf(msg, sizeof(msg), "FAAD error %d", static_cast<int>(frame_info.error));
            detail = msg;
            return MP3GAIN_AAC_ERR_DECODE;
        }

        if (analyze_mode) {
            if (frame_info.error == 0 && frame_info.samples > 0) {
                if (decoded_frames) {
                    (*decoded_frames)++;
                }
                if (pcm) {
                    if (!sample_buffer) {
                        detail = "FAAD no devolvio muestras";
                        return MP3GAIN_AAC_ERR_INTERNAL;
                    }
                    const uint32_t count = static_cast<uint32_t>(frame_info.samples);
                    if (pcm(pcm_user, static_cast<const double*>(sample_buffer),
                            count, static_cast<uint32_t>(ctx.channels)) != 0) {
                        detail = "cancelado";
                        return MP3GAIN_AAC_ERR_CANCELLED;
                    }
                }
            }
            free_fixups(guard.gd);
        }
    }
    return MP3GAIN_AAC_OK;
}

MP4ItmfItem* find_metadata(MP4ItmfItemList* list, const char* name)
{
    if (!list) {
        return NULL;
    }
    for (uint32_t i = 0; i < list->size; ++i) {
        MP4ItmfItem* item = &list->elements[i];
        if (item->name && strcmp(item->name, name) == 0) {
            return item;
        }
    }
    return NULL;
}

bool item_to_c_string(MP4ItmfItem* item, char* buf, size_t buf_len)
{
    if (!item || !buf || buf_len == 0 || item->dataList.size < 1) {
        return false;
    }
    MP4ItmfData* data = &item->dataList.elements[0];
    if (!data->value || data->valueSize == 0) {
        return false;
    }
    size_t copy_len = data->valueSize;
    if (copy_len > buf_len - 1) {
        copy_len = buf_len - 1;
    }
    memcpy(buf, data->value, copy_len);
    buf[copy_len] = '\0';
    return true;
}

bool parse_float_item(MP4ItmfItem* item, double* out_value)
{
    char buf[128];
    if (!item_to_c_string(item, buf, sizeof(buf))) {
        return false;
    }
    char* end = NULL;
    const double value = strtod(buf, &end);
    if (end == buf) {
        return false;
    }
    *out_value = value;
    return true;
}

bool parse_int2_item(MP4ItmfItem* item, int32_t* out_a, int32_t* out_b)
{
    char buf[128];
    if (!item_to_c_string(item, buf, sizeof(buf))) {
        return false;
    }
    int a = 0;
    int b = 0;
    if (sscanf(buf, "%d,%d", &a, &b) != 2) {
        return false;
    }
    *out_a = a;
    *out_b = b;
    return true;
}

bool set_tag(MP4FileHandle file,
             MP4ItmfItemList* list,
             const char* name,
             const char* value)
{
    const size_t value_len = strlen(value);
    MP4ItmfItem* item = find_metadata(list, name);
    if (item) {
        if (item->dataList.size < 1) {
            return false;
        }
        MP4ItmfData* data = &item->dataList.elements[0];
        free(data->value);
        data->value = reinterpret_cast<uint8_t*>(strdup(value));
        if (!data->value) {
            data->valueSize = 0;
            return false;
        }
        data->valueSize = static_cast<uint32_t>(value_len);
        return MP4ItmfSetItem(file, item);
    }

    item = MP4ItmfItemAlloc("----", 1);
    if (!item) {
        return false;
    }
    item->name = strdup(name);
    item->mean = strdup("com.apple.iTunes");
    if (!item->name || !item->mean) {
        MP4ItmfItemFree(item);
        return false;
    }
    MP4ItmfData* data = &item->dataList.elements[0];
    data->typeCode = MP4_ITMF_BT_UTF8;
    data->value = reinterpret_cast<uint8_t*>(strdup(value));
    if (!data->value) {
        MP4ItmfItemFree(item);
        return false;
    }
    data->valueSize = static_cast<uint32_t>(value_len);
    const bool added = MP4ItmfAddItem(file, item);
    MP4ItmfItemFree(item);
    return added;
}

bool clear_tag(MP4FileHandle file, MP4ItmfItemList* list, const char* name)
{
    MP4ItmfItem* item = find_metadata(list, name);
    if (!item) {
        return true;
    }
    return MP4ItmfRemoveItem(file, item);
}

bool is_managed_item(MP4ItmfItem* item)
{
    if (!item || !item->code || strcmp(item->code, "----") != 0 || !item->name) {
        return false;
    }
    for (uint32_t i = 0; i < kTagCount; ++i) {
        if (strcmp(item->name, kTagNames[i]) == 0) {
            return true;
        }
    }
    return false;
}

uint64_t fnv1a_update(uint64_t hash, const void* data, size_t len)
{
    const uint8_t* bytes = static_cast<const uint8_t*>(data);
    for (size_t i = 0; i < len; ++i) {
        hash ^= static_cast<uint64_t>(bytes[i]);
        hash *= 1099511628211ULL;
    }
    return hash;
}

uint64_t item_fingerprint(MP4ItmfItem* item)
{
    uint64_t hash = 1469598103934665603ULL;
    if (item->code) {
        hash = fnv1a_update(hash, item->code, strlen(item->code) + 1);
    }
    if (item->mean) {
        hash = fnv1a_update(hash, item->mean, strlen(item->mean) + 1);
    }
    if (item->name) {
        hash = fnv1a_update(hash, item->name, strlen(item->name) + 1);
    }
    hash = fnv1a_update(hash, &item->dataList.size, sizeof(item->dataList.size));
    for (uint32_t i = 0; i < item->dataList.size; ++i) {
        MP4ItmfData* data = &item->dataList.elements[i];
        const uint8_t type_code = static_cast<uint8_t>(data->typeCode);
        hash = fnv1a_update(hash, &data->typeSetIdentifier, sizeof(data->typeSetIdentifier));
        hash = fnv1a_update(hash, &type_code, sizeof(type_code));
        hash = fnv1a_update(hash, &data->locale, sizeof(data->locale));
        hash = fnv1a_update(hash, &data->valueSize, sizeof(data->valueSize));
        if (data->value && data->valueSize > 0) {
            hash = fnv1a_update(hash, data->value, data->valueSize);
        }
    }
    return hash;
}

void format_float_value(double value, char* buf, size_t buf_len)
{
    snprintf(buf, buf_len, "%-.2f", value);
}

void format_int2_value(int32_t a, int32_t b, char* buf, size_t buf_len)
{
    snprintf(buf, buf_len, "%d,%d", static_cast<int>(a), static_cast<int>(b));
}

bool apply_tag_updates(MP4FileHandle file,
                       MP4ItmfItemList* list,
                       const mp3gain_aac_tag_updates* updates,
                       uint32_t clear_mask,
                       std::string& detail)
{
    const uint32_t set_mask = updates ? updates->set_mask : 0;
    for (uint32_t i = 0; i < kTagCount; ++i) {
        const uint32_t bit = 1u << i;
        if ((clear_mask & bit) && !(set_mask & bit)) {
            if (!clear_tag(file, list, kTagNames[i])) {
                detail = "no se pudo borrar una etiqueta ilst";
                return false;
            }
        }
    }
    if (!updates || set_mask == 0) {
        return true;
    }

    char buf[128];

    if (set_mask & MP3GAIN_AAC_TAG_ALBUM_GAIN) {
        format_float_value(updates->album_gain, buf, sizeof(buf));
        if (!set_tag(file, list, kTagNames[1], buf)) {
            detail = "no se pudo escribir replaygain_album_gain";
            return false;
        }
    }
    if (set_mask & MP3GAIN_AAC_TAG_ALBUM_PEAK) {
        format_float_value(updates->album_peak, buf, sizeof(buf));
        if (!set_tag(file, list, kTagNames[3], buf)) {
            detail = "no se pudo escribir replaygain_album_peak";
            return false;
        }
    }
    if (set_mask & MP3GAIN_AAC_TAG_ALBUM_MINMAX) {
        format_int2_value(updates->album_minmax_min, updates->album_minmax_max,
                          buf, sizeof(buf));
        if (!set_tag(file, list, kTagNames[5], buf)) {
            detail = "no se pudo escribir replaygain_album_minmax";
            return false;
        }
    }
    if (set_mask & MP3GAIN_AAC_TAG_TRACK_GAIN) {
        format_float_value(updates->track_gain, buf, sizeof(buf));
        if (!set_tag(file, list, kTagNames[0], buf)) {
            detail = "no se pudo escribir replaygain_track_gain";
            return false;
        }
    }
    if (set_mask & MP3GAIN_AAC_TAG_TRACK_PEAK) {
        format_float_value(updates->track_peak, buf, sizeof(buf));
        if (!set_tag(file, list, kTagNames[2], buf)) {
            detail = "no se pudo escribir replaygain_track_peak";
            return false;
        }
    }
    if (set_mask & MP3GAIN_AAC_TAG_TRACK_MINMAX) {
        format_int2_value(updates->track_minmax_min, updates->track_minmax_max,
                          buf, sizeof(buf));
        if (!set_tag(file, list, kTagNames[4], buf)) {
            detail = "no se pudo escribir replaygain_track_minmax";
            return false;
        }
    }
    if (set_mask & MP3GAIN_AAC_TAG_UNDO) {
        format_int2_value(updates->undo_left, updates->undo_right, buf, sizeof(buf));
        if (!set_tag(file, list, kTagNames[6], buf)) {
            detail = "no se pudo escribir replaygain_undo";
            return false;
        }
    }
    return true;
}

struct FixupCopy {
    uint32_t sample_id;
    uint32_t sample_offset;
    uint8_t bit_offset;
    uint8_t channel;
    uint8_t orig_gain;
};

} // namespace

extern "C" int32_t mp3gain_aac_probe(const char* path,
                                     mp3gain_aac_probe_info* out_info,
                                     char* err,
                                     size_t err_len)
{
    clear_error(err, err_len);
    if (!path || !out_info) {
        set_error(err, err_len, "argumento nulo");
        return MP3GAIN_AAC_ERR_INVALID_ARG;
    }
    memset(out_info, 0, sizeof(*out_info));
    try {
        std::string detail;
        ReadContext ctx;
        const int32_t rc = open_read(path, ctx, detail);
        if (rc != MP3GAIN_AAC_OK) {
            set_error(err, err_len, "%s", detail.c_str());
            return rc;
        }
        out_info->sample_rate = ctx.sample_rate;
        out_info->channels = ctx.track_channels;
        out_info->decode_channels = ctx.channels;
        out_info->sample_count = ctx.sample_count;
        return MP3GAIN_AAC_OK;
    } catch (const std::exception& ex) {
        set_error(err, err_len, "excepcion: %s", ex.what());
        return MP3GAIN_AAC_ERR_INTERNAL;
    } catch (...) {
        set_error(err, err_len, "excepcion desconocida");
        return MP3GAIN_AAC_ERR_INTERNAL;
    }
}

extern "C" int32_t mp3gain_aac_analyze(const char* path,
                                       mp3gain_aac_progress_cb progress,
                                       void* progress_user,
                                       mp3gain_aac_pcm_cb pcm,
                                       void* pcm_user,
                                       mp3gain_aac_scan_info* out_scan,
                                       char* err,
                                       size_t err_len)
{
    clear_error(err, err_len);
    if (!path || !out_scan) {
        set_error(err, err_len, "argumento nulo");
        return MP3GAIN_AAC_ERR_INVALID_ARG;
    }
    memset(out_scan, 0, sizeof(*out_scan));
    try {
        std::string detail;
        ReadContext ctx;
        int32_t rc = open_read(path, ctx, detail);
        if (rc != MP3GAIN_AAC_OK) {
            set_error(err, err_len, "%s", detail.c_str());
            return rc;
        }
        GainDataGuard guard(true);
        uint64_t decoded_frames = 0;
        rc = decode_samples(ctx, guard, true, progress, progress_user,
                            pcm, pcm_user, &decoded_frames, detail);
        if (rc != MP3GAIN_AAC_OK) {
            set_error(err, err_len, "%s", detail.c_str());
            return rc;
        }
        out_scan->sample_rate = ctx.sample_rate;
        out_scan->channels = ctx.track_channels;
        out_scan->decode_channels = ctx.channels;
        out_scan->sample_count = ctx.sample_count;
        out_scan->decoded_frames = decoded_frames;
        out_scan->min_gain = guard.gd.min_gain;
        out_scan->max_gain = guard.gd.max_gain;
        return MP3GAIN_AAC_OK;
    } catch (const std::exception& ex) {
        set_error(err, err_len, "excepcion: %s", ex.what());
        return MP3GAIN_AAC_ERR_INTERNAL;
    } catch (...) {
        set_error(err, err_len, "excepcion desconocida");
        return MP3GAIN_AAC_ERR_INTERNAL;
    }
}

extern "C" int32_t mp3gain_aac_read_tags(const char* path,
                                         mp3gain_aac_tags* out_tags,
                                         char* err,
                                         size_t err_len)
{
    clear_error(err, err_len);
    if (!path || !out_tags) {
        set_error(err, err_len, "argumento nulo");
        return MP3GAIN_AAC_ERR_INVALID_ARG;
    }
    memset(out_tags, 0, sizeof(*out_tags));
    try {
        std::string detail;
        ReadContext ctx;
        const int32_t rc = open_read(path, ctx, detail);
        if (rc != MP3GAIN_AAC_OK) {
            set_error(err, err_len, "%s", detail.c_str());
            return rc;
        }
        MP4SetLibFunc(quiet_mp4_log);
        MP4ItmfItemList* list = MP4ItmfGetItems(ctx.file);
        if (!list) {
            set_error(err, err_len, "no se pudieron leer las etiquetas ilst");
            return MP3GAIN_AAC_ERR_TAG;
        }
        double value = 0.0;
        int32_t a = 0;
        int32_t b = 0;
        MP4ItmfItem* item = find_metadata(list, kTagNames[0]);
        if (item && parse_float_item(item, &value)) {
            out_tags->has_track_gain = 1;
            out_tags->track_gain = value;
        }
        item = find_metadata(list, kTagNames[1]);
        if (item && parse_float_item(item, &value)) {
            out_tags->has_album_gain = 1;
            out_tags->album_gain = value;
        }
        item = find_metadata(list, kTagNames[2]);
        if (item && parse_float_item(item, &value)) {
            out_tags->has_track_peak = 1;
            out_tags->track_peak = value;
        }
        item = find_metadata(list, kTagNames[3]);
        if (item && parse_float_item(item, &value)) {
            out_tags->has_album_peak = 1;
            out_tags->album_peak = value;
        }
        item = find_metadata(list, kTagNames[4]);
        if (item && parse_int2_item(item, &a, &b)) {
            out_tags->has_track_minmax = 1;
            out_tags->track_minmax_min = a;
            out_tags->track_minmax_max = b;
        }
        item = find_metadata(list, kTagNames[5]);
        if (item && parse_int2_item(item, &a, &b)) {
            out_tags->has_album_minmax = 1;
            out_tags->album_minmax_min = a;
            out_tags->album_minmax_max = b;
        }
        item = find_metadata(list, kTagNames[6]);
        if (item && parse_int2_item(item, &a, &b)) {
            out_tags->has_undo = 1;
            out_tags->undo_left = a;
            out_tags->undo_right = b;
        }
        MP4ItmfItemListFree(list);
        return MP3GAIN_AAC_OK;
    } catch (const std::exception& ex) {
        set_error(err, err_len, "excepcion: %s", ex.what());
        return MP3GAIN_AAC_ERR_INTERNAL;
    } catch (...) {
        set_error(err, err_len, "excepcion desconocida");
        return MP3GAIN_AAC_ERR_INTERNAL;
    }
}

extern "C" int32_t mp3gain_aac_metadata_fingerprint(const char* path,
                                                    uint64_t* out_hash,
                                                    char* err,
                                                    size_t err_len)
{
    clear_error(err, err_len);
    if (!path || !out_hash) {
        set_error(err, err_len, "argumento nulo");
        return MP3GAIN_AAC_ERR_INVALID_ARG;
    }
    *out_hash = 0;
    try {
        std::string detail;
        ReadContext ctx;
        int32_t rc = open_read(path, ctx, detail);
        if (rc != MP3GAIN_AAC_OK) {
            set_error(err, err_len, "%s", detail.c_str());
            return rc;
        }
        MP4SetLibFunc(quiet_mp4_log);
        MP4ItmfItemList* list = MP4ItmfGetItems(ctx.file);
        if (!list) {
            set_error(err, err_len, "no se pudieron leer las etiquetas ilst");
            return MP3GAIN_AAC_ERR_TAG;
        }
        std::vector<uint64_t> hashes;
        for (uint32_t i = 0; i < list->size; ++i) {
            MP4ItmfItem* item = &list->elements[i];
            if (!is_managed_item(item)) {
                hashes.push_back(item_fingerprint(item));
            }
        }
        MP4ItmfItemListFree(list);
        std::sort(hashes.begin(), hashes.end());
        uint64_t aggregate = 1469598103934665603ULL;
        const uint64_t count = static_cast<uint64_t>(hashes.size());
        aggregate = fnv1a_update(aggregate, &count, sizeof(count));
        for (size_t i = 0; i < hashes.size(); ++i) {
            aggregate = fnv1a_update(aggregate, &hashes[i], sizeof(hashes[i]));
        }
        *out_hash = aggregate;
        return MP3GAIN_AAC_OK;
    } catch (const std::exception& ex) {
        set_error(err, err_len, "excepcion: %s", ex.what());
        return MP3GAIN_AAC_ERR_INTERNAL;
    } catch (...) {
        set_error(err, err_len, "excepcion desconocida");
        return MP3GAIN_AAC_ERR_INTERNAL;
    }
}

extern "C" int32_t mp3gain_aac_apply(const char* input_path,
                                     const char* output_path,
                                     int32_t left_gain,
                                     int32_t right_gain,
                                     const mp3gain_aac_tag_updates* updates,
                                     uint32_t clear_mask,
                                     mp3gain_aac_apply_info* out_info,
                                     mp3gain_aac_progress_cb progress,
                                     void* progress_user,
                                     char* err,
                                     size_t err_len)
{
    clear_error(err, err_len);
    if (!input_path || !output_path) {
        set_error(err, err_len, "argumento nulo");
        return MP3GAIN_AAC_ERR_INVALID_ARG;
    }
    if (out_info) {
        memset(out_info, 0, sizeof(*out_info));
        out_info->min_gain = 255;
    }
    try {
        std::string detail;
        std::vector<FixupCopy> fixups;
        MP4TrackId track_id = MP4_INVALID_TRACK_ID;
        uint32_t modified_fields = 0;
        uint8_t min_gain = 255;
        uint8_t max_gain = 0;
        bool wrap_error = false;
        const bool needs_scan = (left_gain != 0 || right_gain != 0);
        {
            ReadContext ctx;
            int32_t rc = open_read(input_path, ctx, detail);
            if (rc != MP3GAIN_AAC_OK) {
                set_error(err, err_len, "%s", detail.c_str());
                return rc;
            }
            track_id = ctx.track;
            if (ctx.track_channels != 2 && left_gain != right_gain) {
                set_error(err, err_len,
                    "individual channel adjustments are only supported on "
                    "2-channel (stereo) files.");
                return MP3GAIN_AAC_ERR_CHANNEL;
            }
            if (needs_scan) {
                GainDataGuard guard(false);
                uint64_t decoded_frames = 0;
                rc = decode_samples(ctx, guard, false, progress, progress_user,
                                    NULL, NULL, &decoded_frames, detail);
                if (rc != MP3GAIN_AAC_OK) {
                    set_error(err, err_len, "%s", detail.c_str());
                    return rc;
                }
                for (GainFixupPtr gf = guard.gd.GainHead; gf; gf = gf->next) {
                    const int delta = (gf->channel == 0) ? left_gain : right_gain;
                    const int new_gain = static_cast<int>(gf->orig_gain) + delta;
                    if (new_gain < 0 || new_gain > 255) {
                        set_error(err, err_len, "Wrap while modifying gain.");
                        return MP3GAIN_AAC_ERR_WRAP;
                    }
                    FixupCopy copy;
                    copy.sample_id = static_cast<uint32_t>(gf->sampleId);
                    copy.sample_offset = static_cast<uint32_t>(gf->sample_offset);
                    copy.bit_offset = gf->bit_offset;
                    copy.channel = gf->channel;
                    copy.orig_gain = gf->orig_gain;
                    fixups.push_back(copy);
                }
            }
        }

        MP4SetLibFunc(quiet_mp4_log);
        MP4FileHandle mod = MP4Modify(input_path, 0, 0);
        if (!mod) {
            set_error(err, err_len, "no se pudo abrir el archivo para modificacion");
            return MP3GAIN_AAC_ERR_CONTAINER;
        }
        MP4ItmfItemList* list = MP4ItmfGetItems(mod);
        if (!list) {
            MP4Close(mod);
            set_error(err, err_len, "no se pudieron leer las etiquetas ilst");
            return MP3GAIN_AAC_ERR_TAG;
        }

        bool ok = true;
        if (!fixups.empty()) {
            MP4MetaFile* meta = reinterpret_cast<MP4MetaFile*>(mod);
            for (size_t i = 0; i < fixups.size(); ++i) {
                const FixupCopy& copy = fixups[i];
                const int delta = (copy.channel == 0) ? left_gain : right_gain;
                const int new_gain_int = static_cast<int>(copy.orig_gain) + delta;
                if (new_gain_int < 0 || new_gain_int > 255) {
                    wrap_error = true;
                    ok = false;
                    detail = "Wrap while modifying gain.";
                    break;
                }
                const uint8_t new_gain = static_cast<uint8_t>(new_gain_int);
                meta->ModifySampleByte(track_id, copy.sample_id, new_gain,
                                       copy.sample_offset, copy.bit_offset);
                ++modified_fields;
                if (new_gain != 0) {
                    if (new_gain < min_gain) {
                        min_gain = new_gain;
                    }
                    if (new_gain > max_gain) {
                        max_gain = new_gain;
                    }
                }
            }
        }
        if (ok && !apply_tag_updates(mod, list, updates, clear_mask, detail)) {
            ok = false;
        }
        MP4Close(mod);
        MP4ItmfItemListFree(list);
        if (!ok) {
            set_error(err, err_len, "%s",
                      detail.empty() ? "no se pudieron escribir las etiquetas" : detail.c_str());
            return wrap_error ? MP3GAIN_AAC_ERR_WRAP : MP3GAIN_AAC_ERR_TAG;
        }
        if (!MP4Optimize(input_path, output_path, 0)) {
            set_error(err, err_len, "no se pudo optimizar el contenedor MP4 de salida");
            return MP3GAIN_AAC_ERR_CONTAINER;
        }
        if (out_info) {
            out_info->modified_fields = modified_fields;
            out_info->min_gain = min_gain;
            out_info->max_gain = max_gain;
        }
        if (progress) {
            progress(progress_user, 100);
        }
        return MP3GAIN_AAC_OK;
    } catch (const std::exception& ex) {
        set_error(err, err_len, "excepcion: %s", ex.what());
        return MP3GAIN_AAC_ERR_INTERNAL;
    } catch (...) {
        set_error(err, err_len, "excepcion desconocida");
        return MP3GAIN_AAC_ERR_INTERNAL;
    }
}
