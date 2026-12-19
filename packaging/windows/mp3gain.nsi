; Instalador NSIS de MP3Gain (por usuario, Windows).
; Uso:
;   makensis /DVERSION=2.0.0 /DFILE_VERSION=2.0.0.0 ^
;     /DSOURCE_DIR=<carpeta con exe> /DOUTFILE=<setup.exe> ^
;     /DROOT_DIR=<raiz del repo> /DICON_FILE=<mp3gain.ico> mp3gain.nsi

Unicode true
!include "MUI2.nsh"
!include "FileFunc.nsh"

!ifndef VERSION
  !define VERSION "0.0.0"
!endif
!ifndef FILE_VERSION
  !define FILE_VERSION "0.0.0.0"
!endif
!ifndef SOURCE_DIR
  !define SOURCE_DIR "target\release"
!endif
!ifndef OUTFILE
  !define OUTFILE "MP3Gain-Setup-${VERSION}.exe"
!endif
!ifndef ROOT_DIR
  !define ROOT_DIR "."
!endif
!ifndef ICON_FILE
  !define ICON_FILE "packaging\windows\mp3gain.ico"
!endif

!define APP_NAME "MP3Gain"
!define APP_EXE "mp3gain-gui.exe"
!define CLI_EXE "mp3gain.exe"
!define COMPANY "Liubis Lastre"
!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\MP3Gain"

Name "MP3Gain Rust ${VERSION}"
Caption "MP3Gain Rust ${VERSION}"
OutFile "${OUTFILE}"
InstallDir "$LOCALAPPDATA\Programs\MP3Gain"
InstallDirRegKey HKCU "Software\MP3Gain" "InstallDir"
RequestExecutionLevel user
SetCompressor /SOLID lzma

Icon "${ICON_FILE}"
UninstallIcon "${ICON_FILE}"

VIProductVersion "${FILE_VERSION}"
VIAddVersionKey "ProductName" "MP3Gain"
VIAddVersionKey "FileDescription" "MP3Gain Rust installer (fork de MP3Gain/AACGain)"
VIAddVersionKey "CompanyName" "${COMPANY}"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "GPL-2.0-or-later / LGPL-2.1-or-later; Copyright (C) 2026 Liubis Lastre; MP3Gain Rust, fork based on MP3Gain by Glen Sawyer and AACGain by David Lasker"

!define MUI_ICON "${ICON_FILE}"
!define MUI_UNICON "${ICON_FILE}"
!define MUI_ABORTWARNING
!define MUI_FINISHPAGE_RUN "$INSTDIR\${APP_EXE}"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_LICENSE "${ROOT_DIR}\LICENSE"
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "Spanish"

Function .onInit
  SetShellVarContext current
  !insertmacro MUI_LANGDLL_DISPLAY
FunctionEnd

Function un.onInit
  SetShellVarContext current
  !insertmacro MUI_UNGETLANGUAGE
FunctionEnd

Section "Main program files (required)" SecMain
  SectionIn RO
  SetOutPath "$INSTDIR"
  SetOverwrite on
  File "${SOURCE_DIR}\${APP_EXE}"
  File "${SOURCE_DIR}\${CLI_EXE}"
  File "${ROOT_DIR}\LICENSE"
  File "${ROOT_DIR}\LICENSE-GPL-2.0"
  File "${ROOT_DIR}\LICENSE-LGPL-2.1"
  File "${ROOT_DIR}\NOTICE"
  File "${ROOT_DIR}\README.md"
  File "${ROOT_DIR}\README.en.md"
  WriteUninstaller "$INSTDIR\Uninstall.exe"

  WriteRegStr HKCU "Software\MP3Gain" "InstallDir" "$INSTDIR"
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  IntFmt $0 "0x%08X" $0
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "MP3Gain Rust ${VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "Publisher" "${COMPANY}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\${APP_EXE}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "${UNINSTALL_KEY}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "EstimatedSize" "$0"
SectionEnd

Section "Start Menu shortcut" SecStartMenu
  CreateDirectory "$SMPROGRAMS\MP3Gain Rust"
  CreateShortcut "$SMPROGRAMS\MP3Gain Rust\MP3Gain Rust.lnk" "$INSTDIR\${APP_EXE}" "" "$INSTDIR\${APP_EXE}" 0
  CreateShortcut "$SMPROGRAMS\MP3Gain Rust\Uninstall MP3Gain Rust.lnk" "$INSTDIR\Uninstall.exe" "" "$INSTDIR\Uninstall.exe" 0
SectionEnd

Section /o "Desktop shortcut" SecDesktop
  CreateShortcut "$DESKTOP\MP3Gain Rust.lnk" "$INSTDIR\${APP_EXE}" "" "$INSTDIR\${APP_EXE}" 0
SectionEnd

Section "Uninstall"
  Delete "$INSTDIR\${APP_EXE}"
  Delete "$INSTDIR\${CLI_EXE}"
  Delete "$INSTDIR\LICENSE"
  Delete "$INSTDIR\LICENSE-GPL-2.0"
  Delete "$INSTDIR\LICENSE-LGPL-2.1"
  Delete "$INSTDIR\NOTICE"
  Delete "$INSTDIR\README.md"
  Delete "$INSTDIR\README.en.md"
  Delete "$INSTDIR\Uninstall.exe"
  Delete "$SMPROGRAMS\MP3Gain Rust\MP3Gain Rust.lnk"
  Delete "$SMPROGRAMS\MP3Gain Rust\Uninstall MP3Gain Rust.lnk"
  RMDir "$SMPROGRAMS\MP3Gain Rust"
  Delete "$DESKTOP\MP3Gain Rust.lnk"
  ; Limpieza de accesos directos de versiones anteriores.
  Delete "$SMPROGRAMS\MP3Gain\MP3Gain.lnk"
  Delete "$SMPROGRAMS\MP3Gain\Uninstall MP3Gain.lnk"
  RMDir "$SMPROGRAMS\MP3Gain"
  Delete "$DESKTOP\MP3Gain.lnk"
  RMDir "$INSTDIR"
  DeleteRegKey HKCU "${UNINSTALL_KEY}"
  DeleteRegKey HKCU "Software\MP3Gain"
SectionEnd
