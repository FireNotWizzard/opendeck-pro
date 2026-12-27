# Prépare une machine Windows 10 ou 11 pour compiler OpenDeck Pro.
# Usage : powershell -ExecutionPolicy Bypass -File scripts\setup.ps1 [-Yes] [-Check]
param([switch]$Yes, [switch]$Check)
$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..')

function Have($name) { [bool](Get-Command $name -ErrorAction SilentlyContinue) }

function Get-VcTools {
    $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
    if (-not (Test-Path $vswhere)) { return $null }
    & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
}

function Show-Status {
    $ok = $true
    foreach ($t in 'cargo', 'node', 'pnpm', 'cmake') {
        if (Have $t) { Write-Host ("[OK] {0,-7} {1}" -f $t, (& $t --version | Select-Object -First 1)) }
        else { Write-Host ("[!!] {0,-7} absent" -f $t); $ok = $false }
    }
    if (Have 'node') {
        if ([version](node --version).TrimStart('v') -lt [version]'22.0') { Write-Host '[!!] Node 22 ou plus récent est nécessaire'; $ok = $false }
    }
    if (Get-VcTools) { Write-Host '[OK] outils C++ de Visual Studio' } else { Write-Host '[!!] outils C++ de Visual Studio absents'; $ok = $false }
    if (Have 'ffmpeg') { Write-Host '[OK] ffmpeg' } else { Write-Host '[--] ffmpeg absent (facultatif : export MP3, vidéo, formats rares)' }
    return $ok
}

if ($Check) { if (Show-Status) { exit 0 } else { exit 1 } }

if (-not (Have 'winget')) { throw "winget est nécessaire (App Installer, dans le Microsoft Store)." }
$wanted = @()
if (-not (Have 'cargo')) { $wanted += , @('Rustlang.Rustup') }
if (-not (Have 'node')) { $wanted += , @('OpenJS.NodeJS.LTS') }
if (-not (Have 'cmake')) { $wanted += , @('Kitware.CMake') }
if (-not (Have 'ffmpeg')) { $wanted += , @('Gyan.FFmpeg') }
if (-not (Get-VcTools)) {
    $wanted += , @('Microsoft.VisualStudio.2022.BuildTools', '--override', '--quiet --wait --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended')
}
if ($wanted.Count) {
    Write-Host 'À installer :'; $wanted | ForEach-Object { Write-Host "  $($_[0])" }
    if (-not $Yes -and (Read-Host 'Continuer ? [o/N]') -notmatch '^[oOyY]') { exit 1 }
    foreach ($w in $wanted) {
        winget install --exact --accept-source-agreements --accept-package-agreements --id @w
        if ($LASTEXITCODE -ne 0) { throw "Échec de l'installation de $($w[0])" }
    }
    # Les installateurs modifient le PATH du système, pas celui de cette fenêtre.
    $env:Path = [Environment]::GetEnvironmentVariable('Path', 'Machine') + ';' + [Environment]::GetEnvironmentVariable('Path', 'User')
}
if (-not (Have 'pnpm')) {
    npm install --global (Get-Content package.json -Raw | ConvertFrom-Json).packageManager
    if ($LASTEXITCODE -ne 0) { throw "Échec de l'installation de pnpm" }
}
pnpm install --frozen-lockfile
if ($LASTEXITCODE -ne 0) { throw "Échec de pnpm install" }
if (Test-Path .git) { git config core.hooksPath .githooks }
if (-not (Show-Status)) { throw 'Il manque des éléments ci-dessus. Ouvrez une nouvelle fenêtre puis relancez ce script.' }
Write-Host "`nPrêt. Lancez .\scripts\dev.ps1"
