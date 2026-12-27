#!/usr/bin/env bash
# Lance OpenDeck Pro en développement.
# Usage : scripts/dev.sh             application de bureau
#         scripts/dev.sh web         dans un navigateur, vrai moteur, sortie audio virtuelle
#         scripts/dev.sh web --real  idem, sur la carte son et les contrôleurs de la machine
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
[ -d node_modules ] || { echo "Lancez d'abord ./scripts/setup.sh" >&2; exit 1; }

data="${OPENDECK_DATA:-$PWD/target/dev-data}"
case "${1:-app}" in
  app) shift || true; exec pnpm tauri dev "$@" ;;
  web)
    args=(--virtual) features=(--no-default-features)
    if [ "${2:-}" = --real ]; then args=() features=(); fi
    cargo build -p opendeck-cli ${features[@]+"${features[@]}"}
    ./target/debug/opendeck-cli --data-dir "$data" serve --port 1421 ${args[@]+"${args[@]}"} &
    server=$!
    trap 'kill "$server" 2>/dev/null || true' EXIT
    echo "Interface : http://127.0.0.1:1420"
    pnpm dev ;;
  *) echo "Usage : $0 [web [--real]]" >&2; exit 2 ;;
esac
