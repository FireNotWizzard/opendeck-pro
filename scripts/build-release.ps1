# Construit les installateurs Windows dans release\, avec leurs sommes SHA-256.
# Usage : scripts\build-release.ps1 [-Bundles nsis,msi]
param([string]$Bundles = 'nsis,msi')
$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..')
$root = (Get-Location).Path
function Check($what) { if ($LASTEXITCODE -ne 0) { throw "Échec : $what" } }

$triple = (rustc -vV | Select-String '^host: (.+)$').Matches[0].Groups[1].Value
$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $HOME '.cargo' }
# Même source, même binaire : date du commit et chemins neutres plutôt que ceux de cette machine.
if (-not $env:SOURCE_DATE_EPOCH) { $env:SOURCE_DATE_EPOCH = (git log -1 --format=%ct) }
# Rhai tire sinon une graine de hachage au hasard à chaque compilation.
$env:CONST_RANDOM_SEED = 'opendeck-pro'
# Séparateur 0x1F : les chemins Windows peuvent contenir des espaces.
$env:CARGO_ENCODED_RUSTFLAGS = @("--remap-path-prefix=$root=/opendeck-pro", "--remap-path-prefix=$cargoHome=/cargo", '-Ctarget-feature=+crt-static') -join [char]0x1f

pnpm install --frozen-lockfile; Check 'pnpm install'
cargo build --release --locked -p opendeck-cli; Check 'compilation de opendeck-cli'
$bin = 'apps\desktop\src-tauri\binaries'
New-Item -ItemType Directory -Force $bin | Out-Null
Copy-Item 'target\release\opendeck-cli.exe' "$bin\opendeck-cli-$triple.exe"
node scripts/licences.mjs $triple "$bin\LICENCES-TIERCES.txt"; Check 'licences'

if (Test-Path 'target\release\bundle') { Remove-Item -Recurse -Force 'target\release\bundle' }
# Avec la clé du projet, signe aussi les paquets pour la mise à jour depuis l'application.
$signed = if ($env:TAURI_SIGNING_PRIVATE_KEY) { '--config', 'src-tauri/tauri.update.conf.json' } else { @() }
pnpm tauri build --ci --config src-tauri/tauri.release.conf.json @signed --bundles $Bundles -- --locked; Check 'tauri build'

if (Test-Path release) { Remove-Item -Recurse -Force release }
New-Item -ItemType Directory release | Out-Null
$files = Get-ChildItem 'target\release\bundle' -Recurse -File | Where-Object Extension -In '.msi', '.exe', '.sig'
if (-not $files) { throw 'Aucun paquet produit.' }
$sums = foreach ($f in $files) {
    $name = $f.Name -replace ' ', '-'
    Copy-Item $f.FullName "release\$name"
    if ($f.Extension -eq '.sig') { continue }
    '{0}  {1}' -f (Get-FileHash $f.FullName -Algorithm SHA256).Hash.ToLower(), $name
}
# Fins de ligne Unix : `sha256sum -c` prendrait un retour chariot pour la fin du nom de fichier.
[IO.File]::WriteAllText((Join-Path $root "release\SHA256SUMS-$triple"), (@($sums) -join "`n") + "`n")
Get-ChildItem release | Format-Table Name, Length
