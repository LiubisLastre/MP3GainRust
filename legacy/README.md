# Código legado archivado

Este directorio conserva el código histórico de MP3Gain/AACGain como
referencia funcional y oráculo de compatibilidad de la reescritura en Rust:

- `mp3gain/` — MP3Gain 1.6.2 (CLI, análisis ReplayGain, etiquetas APE/ID3).
- `aacgain/` — AACGain 1.9.0 (soporte AAC/MP4 sobre MP3Gain).
- `VBGUI/` — GUI original de Windows en Visual Basic 6.
- `mp3gainwx/` — prototipo experimental de GUI wxWidgets.
- `website/` — sitio web histórico y archivos de idioma `.mp3gain.ini`.
- `installer/` — instalador NSIS histórico.
- `CVSROOT/` — metadatos históricos de CVS.

El árbol legado se conserva aquí como referencia y oráculo de compatibilidad.
El historial de Git de esta pre-release es un único commit, por lo que no se
conserva una etiqueta con la ubicación anterior. No se modifica el contenido
del legado salvo instrumentación de pruebas o correcciones críticas
documentadas.

Este directorio **no forma parte de los artefactos de release** (ni ZIP, ni
instaladores, ni paquetes Linux/macOS) y está excluido del SBOM. Los oráculos
se construyen sobre copias temporales mediante `scripts/build_legacy.sh` y
`scripts/build_aac_oracle.sh`; los borradores de traducción se generan desde
`legacy/website/lang/` con `mp3gain-harness migrate-legacy-lang`.
