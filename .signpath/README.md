# Firma de código gratuita con SignPath Foundation

MP3Gain es software libre (GPL-2.0-or-later / LGPL-2.1-or-later) y puede firmar
sus binarios de Windows **gratis** con el programa para proyectos open source
de [SignPath Foundation](https://signpath.org). El certificado es emitido a
nombre de SignPath Foundation y la firma se realiza en SignPath.io a partir del
build de GitHub Actions; el editor que muestra Windows pasa a ser
**SignPath Foundation** en lugar de «Editor desconocido».

> La firma Authenticode no elimina automáticamente el primer aviso de
> SmartScreen: Microsoft indica que la reputación se acumula con las descargas y
> ejecuciones correctas. Al firmar siempre con el mismo certificado, la
> reputación del certificado sirve para las versiones siguientes; sin firma cada
> binario empieza de cero. No uses un certificado autofirmado: SmartScreen lo
> trata igual que un ejecutable sin firmar.

## Requisitos de elegibilidad (los gestiona el propietario del repositorio)

- Repositorio **público** en GitHub, con licencia OSI aprobada y sin componentes
  propietarios (el código archivado en `legacy/` también es GPL/LGPL y no se
  incluye en los paquetes).
- Proyecto mantenido y ya publicado en la forma que se quiere firmar (release
  de GitHub con el ZIP portable).
- Política de firma visible en la página principal: sección
  [«Code signing policy»](../README.md#code-signing-policy) del README.
- MFA en GitHub y en SignPath para todas las personas del proyecto.
- Cada release requiere una aprobación manual en SignPath (la aprobación la da
  una persona; el usuario técnico de CI solo puede enviar solicitudes).
- Los jobs de GitHub Actions que intervienen deben ejecutarse en runners
  alojados por GitHub (`windows-latest`, `ubuntu-latest` en este workflow).

## Puesta en marcha (una sola vez)

1. Solicita el alta en <https://signpath.org/apply> indicando la URL del
   repositorio, la licencia GPL-2.0-or-later y el enlace a la release con el
   ejecutable portable. La aprobación puede tardar varios días.
2. Cuando acepten el proyecto, en SignPath.io:
   - Añade el sistema de compilación confiable **GitHub.com** a la organización
     y vincúlalo al proyecto.
   - Instala la [SignPath GitHub App](https://github.com/apps/signpath) en el
     repositorio.
   - Crea el proyecto para este repositorio y una política de firma con
     aprobación manual, por ejemplo `release-signing`.
   - Sube las dos configuraciones de artefacto de este directorio y usa estos
     slugs (o cambia las variables para que coincidan):
     | Slug sugerido | Fichero | Qué firma |
     | --- | --- | --- |
     | `windows-binaries-v1` | [`windows-binaries.xml`](windows-binaries.xml) | `mp3gain.exe` y `mp3gain-gui.exe` |
     | `windows-installer-v1` | [`windows-installer.xml`](windows-installer.xml) | el instalador NSIS `MP3Gain-*-windows-x64-setup.exe` |
   - Crea un usuario técnico de CI con permiso **submitter** (sin aprobación ni
     administración) y genera su token de API.
3. En GitHub → **Settings → Secrets and variables → Actions** configura:

   Variables del repositorio:

   | Variable | Valor |
   | --- | --- |
   | `SIGNPATH_ENABLED` | `true` solo cuando todo lo anterior esté listo |
   | `SIGNPATH_ORGANIZATION_ID` | ID de la organización en SignPath |
   | `SIGNPATH_PROJECT_SLUG` | slug del proyecto, por ejemplo `MP3Gain` |
   | `SIGNPATH_SIGNING_POLICY_SLUG` | `release-signing` |
   | `SIGNPATH_BINARIES_ARTIFACT_CONFIGURATION` | `windows-binaries-v1` |
   | `SIGNPATH_INSTALLER_ARTIFACT_CONFIGURATION` | `windows-installer-v1` |

   Secret del repositorio:

   | Secret | Valor |
   | --- | --- |
   | `SIGNPATH_API_TOKEN` | token del usuario técnico de CI |

   No se guarda ningún certificado ni contraseña privada en GitHub: la clave
   privada permanece en SignPath.io.

4. Publica una release (tag `vX.Y.Z`). El workflow `release.yml`:
   1. Compila `mp3gain.exe` y `mp3gain-gui.exe`.
   2. Los sube como artefacto de GitHub y pide a SignPath que los firme
      (requiere aprobación manual de la primera solicitud; espera hasta 1 hora).
   3. Verifica la firma Authenticode y empaqueta el ZIP portable y el instalador
      NSIS con los ejecutables ya firmados.
   4. Sube el instalador, lo firma con SignPath (segunda aprobación manual) y
      verifica su firma.
   5. Calcula los SHA-256 y los añade a las notas de release; además intenta
      generar una
      [atestación de procedencia](https://docs.github.com/actions/security-for-github-actions/using-artifact-attestations)
      de GitHub (si falla, no bloquea la publicación).
   6. Publica la release con las dos opciones para Windows x64: instalador NSIS
      y ZIP portable.

   Mientras `SIGNPATH_ENABLED` no sea `true`, el workflow sigue publicando sin
   firmar como hasta ahora. Los antiguos secretos `WINDOWS_CERT_PFX_BASE64` y
   `WINDOWS_CERT_PASSWORD` siguen funcionando si algún día se dispone de un
   certificado propio; con `SIGNPATH_ENABLED=true` la ruta de SignPath tiene
   prioridad y no se firma dos veces.

## Verificación de una release firmada

```powershell
# Firma y sello de tiempo
Get-AuthenticodeSignature .\mp3gain-gui.exe |
  Format-List Status, StatusMessage, SignerCertificate, TimeStamperCertificate

# Integridad
Get-FileHash .\MP3Gain-<versión>-windows-x64-portable.zip -Algorithm SHA256
# Compara el resultado con el hash de la sección SHA-256 de las notas de la release.

# Procedencia (si la atestación se generó; gh CLI y repositorio público)
gh attestation verify .\MP3Gain-<versión>-windows-x64-portable.zip -R LiubisLastre/MP3GainRust
```

La firma debe figurar como `Valid`, con el certificado de SignPath Foundation y
un sello de tiempo. Si Windows mantiene el aviso de SmartScreen en las primeras
descargas de una versión nueva, es esperable hasta que el certificado acumule
reputación; la firma sí permite identificar al editor y heredar la reputación
del certificado en versiones posteriores.

Referencias:

- [SignPath Foundation: condiciones para proyectos open source](https://signpath.org/terms.html)
- [SignPath: integración con GitHub Actions](https://docs.signpath.io/trusted-build-systems/github)
- [Configuración de artefactos de SignPath](https://docs.signpath.io/artifact-configuration/syntax)
- [Microsoft: reputación de SmartScreen para desarrolladores](https://learn.microsoft.com/windows/apps/package-and-deploy/smartscreen-reputation)
