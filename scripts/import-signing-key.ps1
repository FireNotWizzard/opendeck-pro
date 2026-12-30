# Range la clé de signature des mises à jour, depuis son fichier .txt, sans jamais l'afficher.
#   scripts\import-signing-key.ps1 C:\cle.txt -GitHub    dans les secrets du dépôt GitHub (outil gh connecté)
#   scripts\import-signing-key.ps1 C:\cle.txt -Session   pour cette fenêtre PowerShell seulement, oubliée à sa fermeture
# Sans option, vérifie seulement que la clé est la bonne.
param([Parameter(Mandatory)][string]$File, [switch]$GitHub, [switch]$Session)
$ErrorActionPreference = 'Stop'
Set-PSDebug -Off # Une trace du script recopierait la clé à l'écran.

if (-not (Test-Path -LiteralPath $File -PathType Leaf)) { throw "Fichier introuvable : $File" }
$full = (Resolve-Path -LiteralPath $File).ProviderPath
$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).ProviderPath
if ($full.StartsWith($root + [IO.Path]::DirectorySeparatorChar, [StringComparison]::OrdinalIgnoreCase)) {
    throw 'Ce fichier est dans le dossier du projet : déplacez-le ailleurs, il finirait par être publié.'
}
# ReadAllText retire la marque invisible que le Bloc-notes ajoute parfois au début.
$key = [IO.File]::ReadAllText($full) -replace '\s', ''
$first = ''
if ($key -match '^[A-Za-z0-9+/=]{200,}$') {
    try { $first = ([Text.Encoding]::UTF8.GetString([Convert]::FromBase64String($key)) -split "`n")[0] } catch { $first = '' }
}
if ($first -notmatch 'secret key') { throw 'Ce fichier ne contient pas une clé privée de signature Tauri.' }

$before = $env:TAURI_SIGNING_PRIVATE_KEY
$env:TAURI_SIGNING_PRIVATE_KEY = $key
Remove-Variable key, first
$keep = $false
try {
    node (Join-Path $root 'scripts/check-signing-key.mjs')
    if ($LASTEXITCODE -ne 0) { throw 'Clé refusée.' }
    if ($GitHub) {
        if (-not (Get-Command gh -ErrorAction SilentlyContinue)) { throw "Installez l'outil gh (https://cli.github.com), puis gh auth login." }
        Push-Location $root
        try {
            # Par l'entrée standard : en argument, la clé serait visible dans la liste des processus.
            $env:TAURI_SIGNING_PRIVATE_KEY | gh secret set TAURI_SIGNING_PRIVATE_KEY
            if ($LASTEXITCODE -ne 0) { throw 'GitHub a refusé le secret.' }
            if ($env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD) {
                $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD | gh secret set TAURI_SIGNING_PRIVATE_KEY_PASSWORD
                if ($LASTEXITCODE -ne 0) { throw 'GitHub a refusé le mot de passe.' }
            }
        } finally { Pop-Location }
        Write-Host 'Clé rangée dans les secrets du dépôt.'
    }
    $keep = [bool]$Session
    if ($Session) { Write-Host 'Clé prête pour cette fenêtre. Lancez .\scripts\build-release.ps1' }
} finally {
    if (-not $keep) { $env:TAURI_SIGNING_PRIVATE_KEY = $before }
}
