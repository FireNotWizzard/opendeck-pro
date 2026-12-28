#!/usr/bin/env bash
# Construit les paquets de la plateforme courante dans release/, avec leurs sommes SHA-256.
# Usage : scripts/build-release.sh [--bundles deb,appimage] [--target triplet]
# Avec TAURI_SIGNING_PRIVATE_KEY, signe aussi les paquets pour la mise à jour depuis l'application.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
root="$PWD"

bundles="" target=""
while [ $# -gt 0 ]; do
  case "$1" in
    --bundles) bundles="$2"; shift 2 ;;
    --target) target="$2"; shift 2 ;;
    *) echo "Usage : $0 [--bundles liste] [--target triplet]" >&2; exit 2 ;;
  esac
done
host="$(rustc -vV | sed -n 's/^host: //p')"
triple="${target:-$host}"
exe=""; case "$triple" in *windows*) exe=.exe ;; esac

# Même source, même binaire : date du commit et chemins neutres plutôt que ceux de cette machine.
SOURCE_DATE_EPOCH="${SOURCE_DATE_EPOCH:-$(git log -1 --format=%ct 2>/dev/null || echo 0)}"
export SOURCE_DATE_EPOCH
export RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=$root=/opendeck-pro --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo"
map="-ffile-prefix-map=$root=/opendeck-pro -ffile-prefix-map=${CARGO_HOME:-$HOME/.cargo}=/cargo"
export CFLAGS="${CFLAGS:-} $map" CXXFLAGS="${CXXFLAGS:-} $map"
# Rhai tire sinon une graine de hachage au hasard à chaque compilation.
export CONST_RANDOM_SEED=opendeck-pro

pnpm install --frozen-lockfile
cargo build --release --locked -p opendeck-cli ${target:+--target "$target"}
out="$root/target/${target:+$target/}release"
mkdir -p apps/desktop/src-tauri/binaries
cp "$out/opendeck-cli$exe" "apps/desktop/src-tauri/binaries/opendeck-cli-$triple$exe"
node scripts/licences.mjs "$triple" apps/desktop/src-tauri/binaries/LICENCES-TIERCES.txt

rm -rf "$out/bundle"
pnpm tauri build --ci --config src-tauri/tauri.release.conf.json \
  ${TAURI_SIGNING_PRIVATE_KEY:+--config src-tauri/tauri.update.conf.json} ${target:+--target "$target"} ${bundles:+--bundles "$bundles"} -- --locked

rm -rf release
mkdir release
find "$out/bundle" -maxdepth 2 -type f \
  \( -name '*.deb' -o -name '*.AppImage' -o -name '*.rpm' -o -name '*.dmg' -o -name '*.msi' -o -name '*.exe' \
  -o -name '*.app.tar.gz' -o -name '*.sig' \) -exec cp {} release/ \;
cd release
# GitHub remplace les espaces par des points dans les noms de fichiers : autant choisir nous-mêmes.
for f in *\ *; do [ -e "$f" ] && mv "$f" "${f// /-}"; done
# L'archive de mise à jour de macOS porte le même nom pour les deux processeurs.
version="$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' "$root/Cargo.toml")"
case "$triple" in aarch64*) arch=aarch64 ;; *) arch=x64 ;; esac
for f in *.app.tar.gz*; do [ -e "$f" ] && mv "$f" "OpenDeck-Pro_${version}_$arch.app.tar.gz${f#*.app.tar.gz}"; done
[ -n "$(ls)" ] || { echo "Aucun paquet produit." >&2; exit 1; }
shopt -s extglob
if command -v sha256sum >/dev/null; then sha256sum -- !(*.sig) >"SHA256SUMS-$triple"; else shasum -a 256 -- !(*.sig) >"SHA256SUMS-$triple"; fi
echo; echo "Paquets dans release/ :"; ls -lh
