#!/usr/bin/env bash
# Donne accès aux contrôleurs DJ lus en USB, sans MIDI. Les contrôleurs MIDI n'en ont pas besoin.
# Usage : install-udev.sh [--check | --add FABRICANT:PRODUIT | --uninstall]
set -euo pipefail

name=69-opendeck-controllers.rules
src="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/$name"
dir="${UDEV_RULES_DIR:-/etc/udev/rules.d}"
dst="$dir/$name"
extra="$dir/69-opendeck-local.rules"

root() { if [ "$(id -u)" -eq 0 ] || [ -n "${UDEV_RULES_DIR:-}" ]; then "$@"; else sudo "$@"; fi; }
reload() {
  [ -n "${UDEV_RULES_DIR:-}" ] && return 0
  if command -v udevadm >/dev/null; then
    root udevadm control --reload-rules || echo "Avertissement : udev n'a pas pu recharger ses règles."
    root udevadm trigger --subsystem-match=hidraw || true
  fi
}

check() {
  local ok=0 found=0 d p v label
  if [ -f "$dst" ] && cmp -s "$src" "$dst"; then echo "[OK] règles installées : $dst"
  else echo "[!!] règles absentes ou différentes : lancez $0"; ok=1; fi
  for d in /sys/class/hidraw/*/; do
    [ -r "$d/device/uevent" ] || continue
    # HID_ID=0003:000006F8:0000B100 : bus, fabricant, produit
    IFS=: read -r _ v _ < <(sed -n 's/^HID_ID=//p' "$d/device/uevent") || continue
    v="$(printf '%s' "${v: -4}" | tr '[:upper:]' '[:lower:]')"
    grep -qs "\"$v\"" "$dst" "$extra" || continue
    found=1
    label="$(sed -n 's/^HID_NAME=//p' "$d/device/uevent")"
    p="/dev/$(basename "$d")"
    if [ -r "$p" ] && [ -w "$p" ]; then echo "[OK] accès en lecture et écriture : $label ($p)"
    else echo "[!!] accès refusé : $label ($p), débranchez puis rebranchez le contrôleur"; ok=1; fi
  done
  [ "$found" = 1 ] || echo "[--] aucun contrôleur USB sans MIDI branché"
  return $ok
}

case "${1:-}" in
  --check) check ;;
  --add)
    id="$(printf '%s' "${2:-}" | tr '[:upper:]' '[:lower:]')"
    [[ "$id" =~ ^[0-9a-f]{4}:[0-9a-f]{4}$ ]] || { echo "Numéro attendu : 1234:5678, tel que l'affiche lsusb." >&2; exit 2; }
    line="SUBSYSTEM==\"hidraw\", ATTRS{idVendor}==\"${id%:*}\", ATTRS{idProduct}==\"${id#*:}\", TAG+=\"uaccess\", MODE=\"0660\", GROUP=\"plugdev\""
    grep -qsxF "$line" "$extra" || printf '%s\n' "$line" | root tee -a "$extra" >/dev/null
    reload
    echo "Contrôleur $id ajouté. Débranchez-le puis rebranchez-le." ;;
  --uninstall) root rm -f "$dst" "$extra"; reload; echo "Règles retirées." ;;
  "")
    root install -D -m 0644 "$src" "$dst"
    reload
    echo "Règles installées. Débranchez puis rebranchez le contrôleur."
    check || true ;;
  *) echo "Usage : $0 [--check | --add FABRICANT:PRODUIT | --uninstall]" >&2; exit 2 ;;
esac
