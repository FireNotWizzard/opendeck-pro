#!/usr/bin/env bash
# Installe, vérifie ou retire les règles udev du Hercules DJ Console Mk2.
# Usage : install-udev.sh [--check|--uninstall]
set -euo pipefail

src="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/99-hercules-mk2.rules"
dir="${UDEV_RULES_DIR:-/etc/udev/rules.d}"
# Installée sous le numéro 69 : `uaccess` n'a d'effet que si la règle passe avant 73-seat-late.rules.
dst="$dir/69-hercules-mk2.rules"

root() { if [ "$(id -u)" -eq 0 ] || [ -n "${UDEV_RULES_DIR:-}" ]; then "$@"; else sudo "$@"; fi; }
reload() {
  [ -n "${UDEV_RULES_DIR:-}" ] && return 0
  if command -v udevadm >/dev/null; then
    root udevadm control --reload-rules || echo "Avertissement : udev n'a pas pu recharger ses règles."
    root udevadm trigger --attr-match=idVendor=06f8 || true
  fi
}

check() {
  local ok=0 found=0 d p v
  if [ -f "$dst" ] && cmp -s "$src" "$dst"; then echo "[OK] règles installées : $dst"
  else echo "[!!] règles absentes ou différentes : lancez $0"; ok=1; fi
  for d in /sys/bus/usb/devices/*/; do
    [ -r "$d/idVendor" ] || continue
    v="$(cat "$d/idVendor")"; p="$(cat "$d/idProduct")"
    if [ "$v" = 06f8 ] && { [ "$p" = b100 ] || [ "$p" = b000 ]; }; then found=1; echo "[OK] contrôleur branché ($v:$p)"; fi
  done
  [ "$found" = 1 ] || echo "[--] aucun Hercules Mk2 branché"
  for d in /sys/class/hidraw/*/; do
    [ -r "$d/device/uevent" ] || continue
    grep -qi '^HID_ID=.*:000006F8:0000B[01]00' "$d/device/uevent" || continue
    p="/dev/$(basename "$d")"
    if [ -r "$p" ] && [ -w "$p" ]; then echo "[OK] accès en lecture et écriture : $p"
    else echo "[!!] accès refusé : $p (débranchez puis rebranchez le contrôleur)"; ok=1; fi
  done
  return $ok
}

case "${1:-}" in
  --check) check ;;
  --uninstall) root rm -f "$dst" "$dir/99-hercules-mk2.rules"; reload; echo "Règles retirées." ;;
  "")
    root install -D -m 0644 "$src" "$dst"
    root rm -f "$dir/99-hercules-mk2.rules"
    reload
    echo "Règles installées. Débranchez puis rebranchez le contrôleur."
    check || true ;;
  *) echo "Usage : $0 [--check|--uninstall]" >&2; exit 2 ;;
esac
