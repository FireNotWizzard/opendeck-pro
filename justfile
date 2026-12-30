# Commandes du projet. Installation de just : https://just.systems
set windows-shell := ["powershell.exe", "-NoLogo", "-Command"]

# Liste des commandes
default:
    @just --list

# Application de bureau en développement
[unix]
dev:
    ./scripts/dev.sh

# Application de bureau en développement
[windows]
dev:
    ./scripts/dev.ps1

# Même application dans un navigateur, vrai moteur, sortie virtuelle
[unix]
web:
    ./scripts/dev.sh web

# Même application dans un navigateur, vrai moteur, sortie virtuelle
[windows]
web:
    ./scripts/dev.ps1 web

# Format, clippy, types et règles de style
check:
    cargo fmt --all --check
    pnpm build
    cargo clippy --workspace --all-targets --locked -- -D warnings
    pnpm lint

# Tests Rust et tests de l'interface
test:
    cargo test --locked
    pnpm test

# Parcours complets dans un navigateur, contre le vrai moteur
e2e:
    pnpm build
    cargo build --locked -p opendeck-cli --no-default-features
    pnpm e2e --trace off

# Tous les contrôles de l'intégration continue, sur cette machine
[unix]
verify *options:
    ./scripts/verify-local.sh {{options}}

# Tous les contrôles de l'intégration continue, sur cette machine
[windows]
verify *options:
    ./scripts/verify-local.ps1 {{options}}

# Failles connues et secrets
audit:
    cargo audit
    pnpm audit --prod
    gitleaks git --no-banner --redact

# Fichiers et commandes aléatoires, durée en secondes
fuzz $OPENDECK_FUZZ_SECS="120":
    cargo test --locked -p opendeck-library --test fuzz -- --nocapture
    cargo test --locked -p opendeck-engine --test monkey -- --nocapture

# Quatre decks, effets, enregistrement et analyse, durée en secondes
endurance $OPENDECK_SOAK_SECS="1800":
    cargo test --release --locked -p opendeck-core --test app -- four_decks --nocapture

# Vraie sortie audio sur un serveur JACK factice, avec débranchement (paquet jackd2)
[linux]
jack:
    cargo test --locked -p opendeck-core --features hardware --test device

# Paquets de la plateforme courante
[unix]
release:
    ./scripts/build-release.sh

# Paquets de la plateforme courante
[windows]
release:
    ./scripts/build-release.ps1
