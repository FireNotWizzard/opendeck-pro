#!/usr/bin/env bash
# Range la clé de signature des mises à jour, depuis son fichier .txt, sans jamais l'afficher.
#   scripts/import-signing-key.sh ~/cle.txt --github          dans les secrets du dépôt GitHub (outil gh connecté)
#   scripts/import-signing-key.sh ~/cle.txt --run COMMANDE    pour cette seule commande, par exemple ./scripts/build-release.sh
# Sans option, vérifie seulement que la clé est la bonne.
set -euo pipefail
set +x # Une trace du script recopierait la clé à l'écran.

usage() { sed -n '3,5s/^# \{0,3\}//p' "$0" >&2; exit 2; }
[ $# -ge 1 ] || usage
file="$1"; shift
mode="${1:-}"; [ $# -eq 0 ] || shift
case "$mode" in '' | --github) [ $# -eq 0 ] || usage ;; --run) [ $# -ge 1 ] || usage ;; *) usage ;; esac

[ -f "$file" ] || { echo "Fichier introuvable : $file" >&2; exit 1; }
here="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -P)"
case "$(cd "$(dirname "$file")" && pwd -P)/" in
  "$here"/*) echo "Ce fichier est dans le dossier du projet : déplacez-le ailleurs, il finirait par être publié." >&2; exit 1 ;;
esac

# Le Bloc-notes ajoute parfois une marque invisible au début et des retours à la ligne à la fin.
key="$(LC_ALL=C tr -d '\357\273\277\r\n\t ' <"$file")"
is_key() { [[ "$key" =~ ^[A-Za-z0-9+/=]{200,}$ ]] && printf %s "$key" | base64 -d 2>/dev/null | head -n1 | LC_ALL=C grep -q 'secret key'; }
is_key || { echo "Ce fichier ne contient pas une clé privée de signature Tauri." >&2; exit 1; }

cd "$here"
export TAURI_SIGNING_PRIVATE_KEY="$key"
unset key
node scripts/check-signing-key.mjs

case "$mode" in
  --github)
    command -v gh >/dev/null || { echo "Installez l'outil gh (https://cli.github.com), puis gh auth login." >&2; exit 1; }
    # Par l'entrée standard : en argument, la clé serait visible dans la liste des processus.
    printf %s "$TAURI_SIGNING_PRIVATE_KEY" | gh secret set TAURI_SIGNING_PRIVATE_KEY
    if [ -n "${TAURI_SIGNING_PRIVATE_KEY_PASSWORD:-}" ]; then
      printf %s "$TAURI_SIGNING_PRIVATE_KEY_PASSWORD" | gh secret set TAURI_SIGNING_PRIVATE_KEY_PASSWORD
    fi
    echo "Clé rangée dans les secrets du dépôt." ;;
  --run) exec "$@" ;;
esac
