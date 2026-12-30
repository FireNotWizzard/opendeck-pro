#!/usr/bin/env bash
# Prépare une machine Linux ou macOS pour compiler OpenDeck Pro.
# Usage : scripts/setup.sh [--yes] [--check]
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."

yes=0 check=0
for a in "$@"; do
  case "$a" in
    --yes | -y) yes=1 ;;
    --check) check=1 ;;
    *) echo "Usage : $0 [--yes] [--check]" >&2; exit 2 ;;
  esac
done

have() { command -v "$1" >/dev/null 2>&1; }
root() { if [ "$(id -u)" -eq 0 ]; then "$@"; else sudo "$@"; fi; }
confirm() {
  [ "$yes" = 1 ] && return 0
  local r
  read -r -p "$1 [o/N] " r </dev/tty || return 1
  [[ "$r" =~ ^[oOyY] ]]
}

status() {
  local bad=0 t
  for t in cargo node pnpm cmake pkg-config; do
    if have "$t"; then printf '[OK] %-11s %s\n' "$t" "$("$t" --version | head -n1)"
    else printf '[!!] %-11s absent\n' "$t"; bad=1; fi
  done
  if have ffmpeg; then echo "[OK] ffmpeg      $(ffmpeg -version | awk 'NR==1{print $3}')"
  else echo "[--] ffmpeg      absent (facultatif : export MP3, vidéo, formats rares)"; fi
  if have node && [ "$(node -p 'process.versions.node.split(".")[0]')" -lt 22 ]; then echo "[!!] Node 22 ou plus récent est nécessaire"; bad=1; fi
  if [ "$(uname -s)" = Linux ] && have pkg-config; then
    for t in alsa jack dbus-1 libudev gtk+-3.0 webkit2gtk-4.1; do
      if pkg-config --exists "$t"; then printf '[OK] %-11s %s\n' "$t" "$(pkg-config --modversion "$t")"
      else printf '[!!] %-11s en-têtes absents\n' "$t"; bad=1; fi
    done
  fi
  return $bad
}

system_packages() {
  case "$(uname -s)" in
    Linux)
      if have apt-get; then
        root apt-get update
        root apt-get install -y build-essential cmake pkg-config curl file git patchelf ffmpeg \
          libasound2-dev libjack-jackd2-dev libdbus-1-dev libudev-dev libgtk-3-dev libwebkit2gtk-4.1-dev \
          libayatana-appindicator3-dev librsvg2-dev
      elif have dnf; then
        root dnf install -y gcc gcc-c++ cmake pkgconf-pkg-config curl file git patchelf \
          alsa-lib-devel pipewire-jack-audio-connection-kit-devel systemd-devel dbus-devel gtk3-devel webkit2gtk4.1-devel libappindicator-gtk3-devel \
          librsvg2-devel
      elif have pacman; then
        root pacman -S --needed --noconfirm base-devel cmake pkgconf curl file git patchelf ffmpeg \
          alsa-lib systemd-libs dbus gtk3 webkit2gtk-4.1 libayatana-appindicator librsvg
        # jack2 et pipewire-jack s'excluent : on garde celui qui est là.
        pkg-config --exists jack || root pacman -S --needed --noconfirm pipewire-jack
      else
        echo "Distribution non reconnue : installez un compilateur C++, CMake et les en-têtes ALSA, udev, GTK 3 et WebKitGTK 4.1." >&2
        return 1
      fi ;;
    Darwin)
      xcode-select -p >/dev/null 2>&1 || { xcode-select --install; echo "Relancez ce script quand les outils Xcode sont installés." >&2; return 1; }
      have brew || { echo "Homebrew est nécessaire : https://brew.sh" >&2; return 1; }
      brew install cmake pkg-config ffmpeg node ;;
    *) echo "Sous Windows, utilisez scripts/setup.ps1." >&2; return 1 ;;
  esac
}

if [ "$check" = 1 ]; then status; exit; fi

confirm "Installer les paquets système nécessaires (droits administrateur) ?" && system_packages

if ! have cargo; then
  if confirm "Installer Rust avec rustup (https://rustup.rs) ?"; then
    curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal
    # shellcheck disable=SC1091
    . "${CARGO_HOME:-$HOME/.cargo}/env"
  fi
fi
have node || { echo "Node 22 ou plus récent est nécessaire : https://nodejs.org" >&2; exit 1; }
if ! have pnpm; then
  # Corepack lit la version exacte de pnpm dans package.json.
  if have corepack; then corepack enable || root corepack enable; else npm install -g "$(node -p 'require("./package.json").packageManager')"; fi
fi

pnpm install --frozen-lockfile
if git rev-parse --git-dir >/dev/null 2>&1; then git config core.hooksPath .githooks; fi

echo
status || { echo "Il manque des éléments ci-dessus." >&2; exit 1; }
echo
echo "Prêt. Lancez ./scripts/dev.sh"
[ "$(uname -s)" = Linux ] && echo "Contrôleur USB sans MIDI : ./deploy/linux/install-udev.sh"
exit 0
