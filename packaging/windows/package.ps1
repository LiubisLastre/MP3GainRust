param(
  [Parameter(Mandatory = $true)]
  [string]$Version,
  [string]$TargetDir = "target/release",
  [string]$OutDir = "dist",
  [string]$Nsis = "makensis"
)

$ErrorActionPreference = "Stop"
$root = (Resolve-Path (Join-Path $PSScriptRoot "../..")).Path
if ([System.IO.Path]::IsPathRooted($TargetDir)) {
  $target = (Resolve-Path $TargetDir).Path
} else {
  $target = (Resolve-Path (Join-Path $root $TargetDir)).Path
}
if ([System.IO.Path]::IsPathRooted($OutDir)) {
  $out = $OutDir
} else {
  $out = Join-Path $root $OutDir
}
New-Item -ItemType Directory -Force -Path $out | Out-Null

$gui = Join-Path $target "mp3gain-gui.exe"
$cli = Join-Path $target "mp3gain.exe"
if (-not (Test-Path $gui)) { throw "No se encontró $gui" }
if (-not (Test-Path $cli)) { throw "No se encontró $cli" }

$portableName = "MP3Gain-$Version-windows-x64-portable"
$stage = Join-Path $out $portableName
if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
New-Item -ItemType Directory -Force -Path $stage | Out-Null
$packageFiles = @(
  $gui,
  $cli,
  (Join-Path $root "LICENSE"),
  (Join-Path $root "LICENSE-GPL-2.0"),
  (Join-Path $root "LICENSE-LGPL-2.1"),
  (Join-Path $root "NOTICE"),
  (Join-Path $root "README.md"),
  (Join-Path $root "README.en.md")
)
foreach ($file in $packageFiles) {
  if (-not (Test-Path $file)) { throw "Falta el archivo requerido: $file" }
  Copy-Item -Path $file -Destination $stage
}
$zip = Join-Path $out "$portableName.zip"
if (Test-Path $zip) { Remove-Item -Force $zip }
Compress-Archive -Path (Join-Path $stage "*") -DestinationPath $zip -CompressionLevel Optimal
Remove-Item -Recurse -Force $stage

if ($Version -match '^(\d+)\.(\d+)\.(\d+)') {
  $fileVersion = "$($Matches[1]).$($Matches[2]).$($Matches[3]).0"
} else {
  $fileVersion = "0.0.0.0"
}
$installer = Join-Path $out "MP3Gain-$Version-windows-x64-setup.exe"
if (Test-Path $installer) { Remove-Item -Force $installer }
$icon = Join-Path $PSScriptRoot "mp3gain.ico"
$nsi = Join-Path $PSScriptRoot "mp3gain.nsi"
$nsisArgs = @(
  "/DVERSION=$Version",
  "/DFILE_VERSION=$fileVersion",
  "/DSOURCE_DIR=$target",
  "/DOUTFILE=$installer",
  "/DROOT_DIR=$root",
  "/DICON_FILE=$icon",
  $nsi
)
& $Nsis @nsisArgs
if ($LASTEXITCODE -ne 0) { throw "makensis falló con código $LASTEXITCODE" }
if (-not (Test-Path $installer)) { throw "No se generó el instalador $installer" }

Write-Host "ZIP portable: $zip"
Write-Host "Instalador:   $installer"
