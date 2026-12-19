# Reglas del proyecto — Rewrite moderno de MP3Gain / AACGain en Rust

> **Estado:** reglas iniciales acordadas con el usuario; todas las decisiones iniciales están cerradas.
> Este documento es la guía vinculante para el rewrite.
> El código legado es la referencia funcional y el oráculo de compatibilidad; no se modifica salvo correcciones críticas o instrumentación de pruebas.

## 1. Objetivo

Modernizar MP3Gain/AACGain con:

- Un núcleo en Rust seguro y mantenible.
- Una CLI moderna y compatible con los flujos existentes.
- Una nueva interfaz gráfica multiplataforma.
- La preservación de la normalización lossless basada en ReplayGain y de las etiquetas existentes.
- Cero recodificación de audio y cero pérdida de calidad.

## 2. Principios rectores

1. **Compatibilidad funcional:** los archivos procesados por la versión clásica deben seguir siendo legibles por la nueva y viceversa.
2. **Integridad del archivo del usuario:** ninguna operación de escritura sin validación, respaldo o recuperación y verificación posterior.
3. **Lossless real:** la ganancia se aplica modificando únicamente el campo de ganancia correspondiente del bitstream y los metadatos; nunca decodificando y recodificando.
4. **Incrementalidad:** entregas por fases; primero paridad MP3, después AAC/MP4 y luego mejoras modernas.
5. **Seguridad y mantenibilidad:** Rust seguro, errores explícitos, sin pánicos ante datos no confiables, dependencias mínimas y auditadas.
6. **Pruebas y observabilidad:** todo comportamiento crítico debe estar cubierto por pruebas y comparado contra el binario original.

## 3. Alcance funcional

### 3.1 Operaciones

- Análisis por pista (Track).
- Análisis por álbum (Album).
- Ganancia manual.
- Aplicación de ganancia sugerida, protección contra clipping y deshacer.
- Lectura, escritura y borrado de etiquetas ReplayGain.
- Modo de solo análisis (dry-run) y salida tabular/JSON/CSV.

### 3.2 Formatos

- **MP3:** obligatorio desde la primera entrega (MVP).
- **AAC en contenedor MP4/M4A/M4V:** confirmado para una fase posterior; la primera integración será vía FFI sobre el código C existente de AACGain (FAAD2 + mp4v2). Un port nativo en Rust se evaluará más adelante.
- Documentar explícitamente lo que no se soporta: DRM, Apple Lossless, HE-AAC/SBR, etc.

### 3.3 Plataformas

- **Decisión confirmada:** Windows como prioridad 1, con arquitectura, núcleo y CI preparados para Linux y macOS desde el inicio.

### 3.4 Interfaz

- **Decisión confirmada:** framework de UI Iced (Rust, multiplataforma).
- Construir primero la CLI y estabilizar el núcleo; después la GUI.

## 4. Reglas de compatibilidad

### 4.1 ReplayGain

- **Decisión confirmada:** implementar el algoritmo clásico exacto de MP3Gain como comportamiento por defecto (análisis estadístico basado en percentil 95 y −20 dBFS, entre otros detalles).
- EBU R128 / ReplayGain 2.0 y true peak se añadirán como modo opcional; no reemplazar el comportamiento clásico por defecto sin decisión explícita.
- Mantener los nombres y formatos de etiquetas: replaygain_track_gain, replaygain_album_gain, replaygain_track_peak, replaygain_album_peak, replaygain_track_minmax, replaygain_album_minmax y replaygain_undo.

### 4.2 Edición lossless de MP3

- Modificar únicamente el campo global gain de cada frame; no tocar los datos de audio más allá de ese campo.
- Mantener los pasos de 1.5 dB de la ganancia aplicada en el bitstream y la precisión en dB en las etiquetas.
- Respetar la semántica de límites 0–255 y el comportamiento histórico de "wrap".
- Soportar MPEG 1/2/2.5 Layer III, CBR y VBR (Xing/Info/VBRI), ID3v2 al inicio y al final, ID3v1 y APE.
- Preservar los bytes no modificados y las etiquetas desconocidas.

### 4.3 AAC/MP4 (cuando aplique)

- Modificar el campo global gain de las muestras AAC sin recodificar.
- Mantener compatibilidad con las etiquetas freeform de iTunes.
- Advertir que deshacer no es bit a bit idéntico y recomendar copia de seguridad.
- Estrategia confirmada: capa FFI sobre el código C existente de AACGain (FAAD2 + mp4v2) en la primera fase de AAC/MP4; evaluar un port nativo en Rust más adelante.

### 4.4 CLI

- **Decisión confirmada:** nueva CLI con subcomandos y un modo de compatibilidad con las opciones históricas (incluidas las barras `/` en Windows y `-` en Unix), conservando los códigos de salida 0/!=0 y la salida tabulada para scripts.
- Añadir salidas legibles para humanos, JSON y CSV como modos nuevos, sin romper los flujos existentes.
- Soportar dry-run y errores claros con código de salida consistente.

## 5. Seguridad de datos

- Escritura atómica: escribir en un temporal en el mismo sistema de archivos, sincronizar, validar, y solo entonces renombrar; nunca truncar el archivo original directamente.
- Ofrecer copia de seguridad configurable o exigir confirmación en operaciones destructivas.
- Verificar invariantes después de escribir (cabeceras, tamaño, etiquetas y reglas de ganancia) antes de reemplazar el original.
- Preservar timestamps y permisos cuando corresponda, equivalente a la opción histórica de preservar timestamp.
- Manejo correcto de rutas Unicode y nombres largos en todas las plataformas.
- Prohibido borrar archivos automáticamente sin confirmación u opción explícita.
- Si el parseo falla, no escribir el archivo: reportar archivo y motivo.

## 6. Arquitectura Rust objetivo

- Workspace Cargo con crates desacoplados:
  - `mp3gain-replaygain`: port del algoritmo clásico.
  - `mp3gain-core`: modelos, errores, API de análisis y edición, abstracción de formatos.
  - `mp3gain-mp3`: parser/editor MP3.
  - `mp3gain-tags`: APE/ID3v2/ID3v1/Lyrics3v2.
  - `mp3gain-aac` / `mp3gain-mp4`: edición AAC/MP4 (fase posterior).
  - `mp3gain-cli`: interfaz de línea de comandos.
  - `mp3gain-gui`: interfaz de escritorio.
  - `mp3gain-harness`: herramienta de desarrollo y golden tests (`publish = false`).
- El núcleo no debe depender de la UI.
- Usar newtypes y tipos de dominio; no exponer detalles de bajo nivel innecesariamente.
- Errores de librería con `thiserror`; en CLI/GUI con `anyhow` y contexto.
- `unsafe` prohibido salvo justificación documentada, encapsulada y probada (por ejemplo, FFI).
- I/O con streaming y buffers acotados; análisis en paralelo con límite de concurrencia.
- Progreso y cancelación mediante traits/canales independientes de la UI.

## 7. Dependencias

- Mínimas, mantenidas activamente, con licencias compatibles y auditables.
- Usar `cargo-deny` y `cargo-audit` en CI.
- Evitar dependencias que recodifiquen audio o librerías C pesadas si existe una alternativa pura en Rust adecuada.

## 8. UI/UX

- Enfoque no destructivo por defecto: analizar antes de aplicar y avisar de clipping.
- Flujo: agregar archivos/carpetas → analizar → revisar resultados → aplicar ganancia → mostrar resumen y opción de deshacer.
- Lista con columnas, selección múltiple, arrastrar y soltar, y ordenamiento.
- Progreso por archivo y global, con cancelación segura.
- Tema claro/oscuro, accesibilidad (teclado, foco, lectores de pantalla) y escalado DPI.
- **Decisión confirmada:** internacionalización desde el inicio con inglés como base y español; diseño compatible con la migración de los INI históricos y del resto de traducciones. Mantener el nombre MP3Gain.
- Mensajes de error claros con archivo, operación y causa.
- Persistencia de preferencias y tamaño de ventana.

## 9. Testing, calidad y CI

- Unit tests para parsers, lógica de ganancia, etiquetas y matemáticas.
- Golden tests contra MP3Gain/AACGain originales: comparar bytes modificados, etiquetas y salida de CLI.
- Corpus con MP3 reales (CBR/VBR, distintos bitrates y sample rates, etiquetas y nombres Unicode) y, en su fase, AAC/MP4.
- Property-based testing y fuzzing de parsers para entradas no confiables.
- Tests de integración de CLI y de escritura atómica/rollback simulando errores.
- CI con formato, clippy con warnings como errores, tests, auditoría y builds multiplataforma.
- Cobertura razonable en el núcleo; no perseguir porcentajes vacíos.
- Criterios de aceptación por fase y registro de decisiones de arquitectura (ADR) cuando corresponda.

## 10. Licencias y atribución

- **Decisión confirmada:** port derivado manteniendo `LGPL-2.1-or-later` para el núcleo MP3 y `GPL-2.0-or-later` para la integración AACGain, con atribución a Glen Sawyer, David Lasker y colaboradores.
- Conservar avisos de copyright y licencias del código original.
- Revisar la compatibilidad de licencias de todas las dependencias nuevas.
- No mezclar código copyleft con componentes que requieran licencias incompatibles.

## 11. Repositorio y código legado

- **Decisión confirmada:** mantener intactas las carpetas históricas durante el desarrollo como referencia y oráculo de compatibilidad; añadir el workspace Rust en la raíz con `crates/` y archivar el legado al final.
- No modificar el código legado salvo instrumentación de pruebas o correcciones críticas.
- Documentar el mapeo entre funcionalidades legadas y nuevas.

## 12. Fases del rewrite

### Fase 0 — Línea base y especificación

- Documentar el comportamiento actual y las opciones de la CLI.
- Crear corpus de archivos y scripts de comparación.
- Definir criterios de aceptación por formato.
- Decisiones iniciales cerradas y documentadas en este archivo (sección 13).

### Fase 1 — Workspace, CI y harness de pruebas

- Crear workspace, toolchain, CI, lints y `cargo-deny`.
- Integrar harness, corpus real y golden baselines contra el binario legado.

### Fase 2 — ReplayGain y edición MP3

- Portar el análisis ReplayGain clásico.
- Implementar parser/editor MP3 lossless y manejo de errores.

### Fase 3 — Etiquetas y CLI

- APE/ID3v2 e interoperabilidad.
- CLI con paridad de comportamiento y salidas modernas.

### Fase 4 — GUI

- Implementar UI sobre el núcleo con progreso, cancelación, procesamiento por lotes y deshacer.

### Fase 5 — AAC/MP4

- Integración vía FFI con AACGain (FAAD2 + mp4v2) como primera implementación.
- Evaluar posteriormente un port nativo en Rust si aporta valor.
- Etiquetas MP4/ilst y advertencias de undo/backup.

### Fase 6 — Modernización funcional

- EBU R128 / ReplayGain 2.0 opcional, true peak, presets, exportaciones, etc.

### Fase 7 — Distribución y cierre

- GitHub Actions multiplataforma: Windows con instalador MSI/NSIS y portable ZIP; Linux con AppImage, .deb y binario CLI; macOS con DMG.
- i18n, documentación, migración desde la versión clásica y retirada controlada del legado.
- Evaluar gestores de paquetes adicionales (winget, Homebrew, Flatpak) cuando el producto esté estable.

## 13. Decisiones

### 13.1 Decisiones confirmadas

1. **Alcance de formatos y estrategia AAC:** MP3 primero (MVP); AAC/MP4 en una fase posterior vía FFI con AACGain (FAAD2 + mp4v2), con posible port nativo a evaluar después.
2. **Licencia y modelo de derivación:** port derivado manteniendo LGPL 2.1 para el núcleo MP3 y GPL v2 para la integración AACGain, con atribución a los autores originales.
3. **Plataformas objetivo:** Windows como prioridad 1, con arquitectura, núcleo y CI preparados para Linux y macOS desde el inicio.
4. **UI:** framework Iced; construir primero la CLI y estabilizar el núcleo, después la GUI.
5. **Compatibilidad de CLI:** nueva CLI con subcomandos, modo de compatibilidad con opciones históricas, salida tabulada y nuevas salidas JSON/CSV.
6. **ReplayGain:** algoritmo clásico exacto por defecto; EBU R128 / ReplayGain 2.0 y true peak como modo opcional.
7. **Gestión del código legado:** mantenerlo intacto como referencia y añadir el workspace Rust en `crates/`.
8. **Nombre e i18n:** mantener el nombre MP3Gain; inglés base y español al inicio, con migración posterior del resto de traducciones históricas.
9. **Distribución y empaquetado:** GitHub Actions multiplataforma; Windows con instalador y portable ZIP, Linux con AppImage/.deb y macOS con DMG; gestores de paquetes adicionales más adelante.
10. **Toolchain:** edición 2024, MSRV 1.85, canal stable con `rustfmt` y `clippy`.
11. **Licencias SPDX:** `LGPL-2.1-or-later` para bibliotecas del núcleo y harness; `GPL-2.0-or-later` para CLI/GUI y AAC/MP4; dependencias permisivas auditadas.
12. **Crates:** prefijo `mp3gain-*`; el harness es `mp3gain-harness` (`publish = false`).
13. **Oráculo y golden:** oráculo compilado en CI Ubuntu con `libmpg123-dev`; local vía `MP3GAIN_LEGACY_BIN`; golden baselines versionados sin binarios legados.
14. **Corpus real:** WAV sintéticos propios codificados con LAME 3.100; MP3 pequeños versionados.

### 13.2 Decisiones abiertas

Ninguna. Todas las decisiones iniciales están cerradas.

## 14. Antipatrones prohibidos

- Recodificar audio para aplicar ganancia.
- Escribir directamente sobre el archivo original sin validación ni atomicidad.
- Perder etiquetas existentes o metadatos desconocidos.
- Usar `unsafe` sin justificación y pruebas.
- Provocar pánicos por datos de entrada (`unwrap`/`expect` en parsers).
- Acoplar el núcleo a la UI.
- Eliminar el código legado antes de alcanzar paridad y validación.
- Introducir dependencias pesadas sin revisión de licencia y seguridad.
