# Lance OpenDeck Pro en développement.
# Usage : scripts\dev.ps1             application de bureau
#         scripts\dev.ps1 web         dans un navigateur, vrai moteur, sortie audio virtuelle
#         scripts\dev.ps1 web -Real   idem, sur la carte son et les contrôleurs de la machine
param([ValidateSet('app', 'web')][string]$Mode = 'app', [switch]$Real)
$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..')
if (-not (Test-Path node_modules)) { throw "Lancez d'abord .\scripts\setup.ps1" }

if ($Mode -eq 'app') { pnpm tauri dev; exit $LASTEXITCODE }

$data = if ($env:OPENDECK_DATA) { $env:OPENDECK_DATA } else { Join-Path $PWD 'target\dev-data' }
# Typé : PowerShell déballe un tableau d'un seul élément, et passerait alors le texte lettre par lettre.
[string[]]$features = if (-not $Real) { '--no-default-features' }
$serve = @('--data-dir', "`"$data`"", 'serve', '--port', '1421')
if (-not $Real) { $serve += '--virtual' }
cargo build -p opendeck-cli @features
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
$exe = if ($IsLinux -or $IsMacOS) { 'opendeck-cli' } else { 'opendeck-cli.exe' }
$server = Start-Process -FilePath (Join-Path $PWD "target/debug/$exe") -ArgumentList $serve -PassThru -NoNewWindow
try { Write-Host 'Interface : http://127.0.0.1:1420'; pnpm dev } finally { if (-not $server.HasExited) { Stop-Process -Id $server.Id } }
