#!/usr/bin/env bash
# Installe chaque paquet de release/ comme le ferait un utilisateur, lance l'application et attend que son
# interface réponde. Modifie la machine : pour l'intégration continue ou une machine d'essai.
# OPENDECK_CAPTURES=dossier : y range une image de l'écran par paquet (Windows et macOS).
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
version="$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' Cargo.toml)"
work="$(mktemp -d)"

# essai <nom> <opendeck-cli> <commande de lancement…>
essai() {
  local name="$1" cli="$2"
  shift 2
  local data="$work/$name"
  mkdir -p "$data"
  if command -v cygpath >/dev/null; then data="$(cygpath -m "$data")"; fi
  [[ "$("$cli" --version)" == *"$version"* ]] || { echo "$name : opendeck-cli ne répond pas $version" >&2; return 1; }
  ouvrir "$name" "$data" 1 "$@"
  if [ -n "${OPENDECK_CAPTURES:-}" ]; then capture "$OPENDECK_CAPTURES/$name" || true; fi
  # Comme après une panne en plein set : arrêt brutal, puis relance immédiate.
  arreter
  ouvrir "$name" "$data" 2 "$@"
  arreter
  echo "$name : installé, lancé, interface active, relancé après un arrêt brutal"
}

# ouvrir <nom> <dossier> <nombre d'ouvertures attendues> <commande…>
ouvrir() {
  local name="$1" data="$2" times="$3" ready=""
  shift 3
  # `--virtual` : les machines d'intégration n'ont pas de carte son.
  "$@" --data-dir "$data" --virtual >"$work/$name.txt" 2>&1 &
  pid=$!
  for _ in $(seq 1 60); do
    if [ "$(grep -rhs '"fenetre":"main"' "$data" | wc -l)" -ge "$times" ]; then ready=1; break; fi
    kill -0 "$pid" 2>/dev/null || break
    sleep 1
  done
  # Encore vivante après ses premières secondes de travail ?
  if [ -n "$ready" ]; then sleep 5; kill -0 "$pid" 2>/dev/null || ready=""; fi
  if [ -z "$ready" ]; then
    arreter
    echo "$name : l'interface n'a pas démarré (ouverture $times)" >&2
    cat "$work/$name.txt" >&2
    find "$data" -name '*.log' -exec cat {} + >&2
    return 1
  fi
}

# `-9` arrête net, comme une vraie panne. Sans lui, le `kill` de Git Bash fige WebView2 au lieu de l'arrêter.
arreter() {
  kill -9 "$pid" 2>/dev/null || true
  wait "$pid" 2>/dev/null || true
}

# Windows : un WebView2 figé garde son dossier occupé. L'application doit alors s'ouvrir avec son dossier de secours.
figer() {
  local data
  data="$(cygpath -m "$work/fige")"
  mkdir -p "$data"
  ouvrir fige "$data" 1 "$@"
  kill "$pid" 2>/dev/null || true
  for _ in $(seq 1 30); do kill -0 "$pid" 2>/dev/null || break; sleep 1; done
  if kill -0 "$pid" 2>/dev/null; then arreter; else wait "$pid" 2>/dev/null || true; fi
  ouvrir fige "$data" 2 "$@"
  arreter
  if [ -d "$data/cache/webview-1" ]; then
    echo "WebView2 figé : application ouverte avec son dossier de secours"
  else
    echo "WebView2 ne s'est pas figé cette fois : dossier de secours inutile"
  fi
}

capture() {
  case "$(uname -s)" in
    Darwin) screencapture -x -t jpg "$1.jpg" ;;
    MINGW* | MSYS*) powershell -NoProfile -Command "Add-Type -AssemblyName System.Windows.Forms,System.Drawing; \$b = [Windows.Forms.Screen]::PrimaryScreen.Bounds; \$i = New-Object Drawing.Bitmap \$b.Width, \$b.Height; [Drawing.Graphics]::FromImage(\$i).CopyFromScreen(0, 0, 0, 0, \$i.Size); \$i.Save('$(cygpath -w "$1.jpg")', [Drawing.Imaging.ImageFormat]::Jpeg)" ;;
  esac
}

case "$(uname -s)" in
  Linux)
    sudo apt-get update -q
    sudo apt-get install -yq xvfb ./release/*.deb
    Xvfb :87 -screen 0 1440x900x24 >/dev/null 2>&1 &
    trap 'kill %1 2>/dev/null || true' EXIT
    export DISPLAY=:87
    essai deb opendeck-cli opendeck-pro
    sudo apt-get remove -yq open-deck-pro
    image="$(find "$PWD/release" -name '*.AppImage')"
    chmod +x "$image"
    (cd "$work" && "$image" --appimage-extract >/dev/null)
    essai appimage "$work/squashfs-root/usr/bin/opendeck-cli" "$work/squashfs-root/AppRun"
    ;;
  Darwin)
    mnt="$work/dmg"
    mkdir "$mnt"
    hdiutil attach -nobrowse -readonly -mountpoint "$mnt" release/*.dmg >/dev/null
    app="/Applications/OpenDeck Pro.app"
    rm -rf "$app"
    cp -R "$mnt/OpenDeck Pro.app" "$app"
    hdiutil detach "$mnt" >/dev/null
    # Une signature incomplète ferait dire à macOS que l'application est « endommagée ».
    codesign --verify --deep --strict --verbose=2 "$app"
    essai dmg "$app/Contents/MacOS/opendeck-cli" "$app/Contents/MacOS/opendeck-pro"
    ;;
  MINGW* | MSYS*)
    # Sans `MSYS_NO_PATHCONV`, Git Bash prendrait `/S` pour un chemin.
    export MSYS_NO_PATHCONV=1
    # Les `.msi` d'abord : ils reprennent sinon le dossier que l'installateur `.exe` laisse dans le registre.
    for m in release/*.msi; do
      if ! msiexec.exe /i "$(cygpath -w "$m")" /qn /norestart /l*v "$(cygpath -w "$work/msi.log")"; then
        iconv -f UTF-16 -t UTF-8 "$work/msi.log" | tail -40 >&2
        exit 1
      fi
      dir="$(cygpath "$PROGRAMFILES")/OpenDeck Pro"
      essai "msi-$(basename "$m" .msi | tail -c 6)" "$dir/opendeck-cli.exe" "$dir/opendeck-pro.exe"
      msiexec.exe /x "$(cygpath -w "$m")" /qn /norestart
      [ ! -e "$dir/opendeck-pro.exe" ] || { echo "$m : désinstallation incomplète" >&2; exit 1; }
    done
    setup="$(find release -name '*-setup.exe')"
    "$setup" /S
    dir="$(cygpath "$LOCALAPPDATA")/OpenDeck Pro"
    essai nsis "$dir/opendeck-cli.exe" "$dir/opendeck-pro.exe"
    figer "$dir/opendeck-pro.exe"
    "$dir/uninstall.exe" /S
    ;;
esac
