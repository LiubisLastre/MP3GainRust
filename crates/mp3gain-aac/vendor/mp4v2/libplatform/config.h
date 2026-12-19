/*
 * config.h portable para el vendor de mp4v2 r355 de mp3gain-aac.
 *
 * Sustituye al libplatform/config.h generado por autoconf. En Windows
 * platform_win32.h no incluye este archivo, pero se proporciona para que
 * platform_posix.h (Linux/macOS) y cualquier cabecera que lo consulte tengan
 * los mismos valores que el build del oráculo.
 */
#ifndef MP4V2_LIBPLATFORM_CONFIG_H
#define MP4V2_LIBPLATFORM_CONFIG_H

#define HAVE_INTTYPES_H 1
#define HAVE_MEMORY_H 1
#define HAVE_STDINT_H 1
#define HAVE_STDLIB_H 1
#define HAVE_STRING_H 1
#define HAVE_SYS_STAT_H 1
#define HAVE_SYS_TYPES_H 1
#define STDC_HEADERS 1

#ifndef _WIN32
#define HAVE_DLFCN_H 1
#define HAVE_STRINGS_H 1
#define HAVE_UNISTD_H 1
#endif

#define PACKAGE "mp4v2"
#define PACKAGE_BUGREPORT "eddyg@myreflection.org"
#define PACKAGE_NAME "MP4v2"
#define PACKAGE_STRING "MP4v2 trunk-r355"
#define PACKAGE_TARNAME "mp4v2"
#define PACKAGE_VERSION "trunk-r355"
#define VERSION "trunk-r355"

/* #undef NEED_LFS_ACTIVATION */

#endif /* MP4V2_LIBPLATFORM_CONFIG_H */
