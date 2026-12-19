# Política de seguridad

## Versiones soportadas

Las versiones publicadas a partir de `v2.0.0` (incluidas las candidatas `v2.0.0-rc.*`)
reciben correcciones de seguridad. Las versiones anteriores del código legado
no se mantienen.

| Versión | ¿Soporte de seguridad? |
|---|---|
| 2.0.x | Sí |
| < 2.0 | No |

## Cómo informar de una vulnerabilidad

No abras un issue público con detalles explotables. Usa el formulario de
**Security Advisories** privado del repositorio en GitHub (pestaña *Security* →
*Advisories* → *Report a vulnerability*) o contacta con los mantenedores del
repositorio de forma privada.

Incluye, si es posible:

- Versión, sistema operativo y arquitectura.
- Descripción del problema y pasos para reproducirlo.
- Archivo de entrada mínimo o corpus que dispare el fallo (sin datos personales).
- Impacto esperado (lectura/escritura fuera de límites, corrupción de archivos,
  denegación de servicio, etc.).

## Alcance

Se consideran problemas de seguridad, entre otros:

- Pánicos, desbordamientos o consumo de memoria no acotado ante MP3, AAC/MP4,
  etiquetas, catálogos JSON, listas M3U o archivos de análisis `.m3g`/`.csv`
  malformados.
- Escrituras fuera del archivo objetivo, corrupción del original ante error o
  cancelación, o temporales huérfanos.
- Acceso no autorizado a archivos, al registro de Windows o a directorios del
  usuario. El importador del registro solo abre la clave con `KEY_READ`.
- Vulnerabilidades en el vendor C/C++ de AAC (FAAD2 2.7 y mp4v2 r355) o en la
  frontera FFI (`unsafe` encapsulado).

No se consideran vulnerabilidades la necesidad de permisos de archivo normales,
las limitaciones documentadas (DRM, ALAC, HE-AAC/SBR, AAC crudo, MP4
fragmentado, undo AAC no bit a bit) ni los avisos de SmartScreen/Gatekeeper en
compilaciones sin firmar.

## Medidas del proyecto

- Parsers con pruebas de propiedad y fuzzing (`fuzz/`) y sin pánicos ante datos
  no confiables.
- Escritura atómica con verificación posterior en todos los formatos.
- `unsafe` prohibido por lint en todo el workspace salvo el módulo FFI de AAC,
  con comentarios `// SAFETY:` y pruebas, más auditoría y ASan en CI.
- Dependencias mínimas auditadas con `cargo-deny` y `cargo-audit` en CI.
- Firma opcional de artefactos y publicación de `SHA256SUMS` en las releases.
