/*
 * config.h portable para el vendor de FAAD2 2.7 de mp3gain-aac.
 *
 * Sustituye al config.h generado por autoconf para compilar libfaad con el
 * crate `cc` en Windows (MSVC), Linux y macOS sin autotools. Los valores
 * siguen la configuración por defecto de FAAD2 2.7 (punto flotante, sin DRM).
 */
#ifndef MP3GAIN_FAAD2_CONFIG_H
#define MP3GAIN_FAAD2_CONFIG_H

#define HAVE_ERRNO_H 1
#define HAVE_FLOAT_H 1
#define HAVE_INTTYPES_H 1
#define HAVE_LIMITS_H 1
#define HAVE_MEMCPY 1
#define HAVE_STDINT_H 1
#define HAVE_STDIO_H 1
#define HAVE_STDLIB_H 1
#define HAVE_STRCHR 1
#define HAVE_STRING_H 1
#define HAVE_SYS_STAT_H 1
#define HAVE_SYS_TYPES_H 1
#define STDC_HEADERS 1

#define PACKAGE "faad2"
#define VERSION "2.7.0"

#ifndef _WIN32
#define HAVE_DLFCN_H 1
#define HAVE_STRINGS_H 1
#define HAVE_SYS_TIME_H 1
#define HAVE_UNISTD_H 1
#define TIME_WITH_SYS_TIME 1
#endif

/* Sin DRM, sin SBR sobre PCM fijo y sin lrintf (igual que el build del oráculo). */
/* #undef FIXED_POINT */
/* #undef DRM */
/* #undef DRM_PS */
/* #undef HAVE_LRINTF */

#endif /* MP3GAIN_FAAD2_CONFIG_H */
