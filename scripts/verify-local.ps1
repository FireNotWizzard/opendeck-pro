# Fait sur cette machine, gratuitement, les contrôles de l'intégration continue.
# Usage : powershell -ExecutionPolicy Bypass -File scripts\verify-local.ps1 [-Rapide] [-Continuer]
#   -Rapide      style, types et tests unitaires : à lancer avant chaque commit
#   -Continuer   va au bout même après un échec, pour tout voir d'un coup
# Un outil d'audit absent est signalé dans le bilan, jamais passé sous silence.
param([switch]$Rapide, [switch]$Continuer)
$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..')
$script:report = @()
$script:failed = 0

function Finish {
    Write-Host "`n-- Bilan --"
    $script:report | ForEach-Object { Write-Host $_ }
    if ($script:failed) { Write-Host "$($script:failed) contrôle(s) en échec."; exit 1 }
    Write-Host 'Tout est bon.'
    exit 0
}
function Step($name, [scriptblock]$run) {
    Write-Host "`n-- $name --"
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $global:LASTEXITCODE = 0
    # Certains outils écrivent leur avancement sur la sortie d'erreur : seul le code de sortie compte.
    $ErrorActionPreference = 'Continue'
    & $run
    $ok = $LASTEXITCODE -eq 0
    $mark = if ($ok) { '[OK]' } else { '[!!]' }
    $script:report += "$mark $name, $([int]$clock.Elapsed.TotalSeconds) s"
    if (-not $ok) {
        $script:failed++
        if (-not $Continuer) { Finish }
    }
}
# L'outil manque : le bilan le dit, avec la façon de l'installer.
function Audit($name, $tool, $how, [scriptblock]$run) {
    if (Get-Command $tool -ErrorAction SilentlyContinue) { Step $name $run }
    else { $script:report += "[--] $name : non fait, il manque $tool ($how)" }
}

if (-not (Test-Path node_modules)) { pnpm install --frozen-lockfile; if ($LASTEXITCODE) { exit 1 } }

Step 'Format Rust' { cargo fmt --all --check }
Step "Règles de l'interface" { pnpm lint }
Step "Tests de l'interface" { pnpm test }
Step "Types et compilation de l'interface" { pnpm build }
Step 'Clippy' { cargo clippy --workspace --all-targets --locked -- -D warnings }
Step 'Tests du moteur et du coeur' { cargo test --locked --no-fail-fast }
if (-not $Rapide) {
    Step "Tests de l'application de bureau" { cargo test --locked -p opendeck-desktop }
    Step 'Serveur pour les parcours' { cargo build --locked -p opendeck-cli --no-default-features }
    Step 'Parcours complets dans un navigateur' { pnpm e2e --trace off }
    Audit 'Failles des dépendances Rust' cargo-audit 'cargo install cargo-audit' { cargo audit }
    Audit 'Licences et provenances' cargo-deny 'cargo install cargo-deny' { cargo deny --all-features check }
    Step "Failles des dépendances de l'interface" { pnpm audit }
    Audit "Secrets dans l'historique" gitleaks 'winget install Gitleaks.Gitleaks' { gitleaks git --no-banner --redact }
}
Finish
