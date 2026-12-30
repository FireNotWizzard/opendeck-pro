#!/usr/bin/env bash
# Fait sur cette machine, gratuitement, les contrôles de l'intégration continue.
# Usage : scripts/verify-local.sh [--rapide] [--continuer]
#   --rapide      style, types et tests unitaires : à lancer avant chaque commit
#   --continuer   va au bout même après un échec, pour tout voir d'un coup
# Un outil d'audit absent est signalé dans le bilan, jamais passé sous silence.
set -uo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.." || exit 1

quick=0 keep=0
for a in "$@"; do
  case "$a" in
    --rapide) quick=1 ;;
    --continuer) keep=1 ;;
    *) sed -n '3,5s/^# \{0,1\}//p' "$0" >&2; exit 2 ;;
  esac
done

report=() failed=0
finish() {
  printf '\n── Bilan ──\n'
  printf '%s\n' "${report[@]}"
  [ "$failed" = 0 ] || { echo "$failed contrôle(s) en échec."; exit 1; }
  echo "Tout est bon."
}
step() {
  local name="$1" t0=$SECONDS; shift
  printf '\n── %s ──\n' "$name"
  if "$@"; then report+=("[OK] $name, $((SECONDS - t0)) s")
  else
    report+=("[!!] $name, $((SECONDS - t0)) s"); failed=$((failed + 1))
    [ "$keep" = 1 ] || finish
  fi
}
have() { command -v "$1" >/dev/null 2>&1; }
# L'outil manque : le bilan le dit, avec la façon de l'installer.
audit() {
  local name="$1" tool="$2" how="$3"; shift 3
  if have "$tool"; then step "$name" "$@"; else report+=("[--] $name : non fait, il manque $tool ($how)"); fi
}

[ -d node_modules ] || pnpm install --frozen-lockfile || exit 1

step "Format Rust" cargo fmt --all --check
step "Règles de l'interface" pnpm lint
step "Tests de l'interface" pnpm test
step "Types et compilation de l'interface" pnpm build
step "Clippy" cargo clippy --workspace --all-targets --locked -- -D warnings
step "Tests du moteur et du cœur" cargo test --locked --no-fail-fast
if [ "$quick" = 0 ]; then
  step "Tests de l'application de bureau" cargo test --locked -p opendeck-desktop
  step "Serveur pour les parcours" cargo build --locked -p opendeck-cli --no-default-features
  step "Parcours complets dans un navigateur" pnpm e2e --trace off
  [ "$(uname -s)" != Linux ] || audit "Vraie sortie audio sur JACK" jackd "paquet jackd2" \
    cargo test --locked -p opendeck-core --features hardware --test device
  audit "Failles des dépendances Rust" cargo-audit "cargo install cargo-audit" cargo audit
  audit "Licences et provenances" cargo-deny "cargo install cargo-deny" cargo deny --all-features check
  step "Failles des dépendances de l'interface" pnpm audit
  audit "Secrets dans l'historique" gitleaks "https://github.com/gitleaks/gitleaks" gitleaks git --no-banner --redact
  audit "Scripts" shellcheck "paquet shellcheck" shellcheck scripts/*.sh .githooks/* deploy/linux/*.sh
  audit "Workflows GitHub" actionlint "https://github.com/rhysd/actionlint" actionlint
fi
finish
