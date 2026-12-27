#!/bin/sh
# Après installation du paquet : le Mk2 déjà branché devient accessible sans redémarrer.
set -e
if command -v udevadm >/dev/null 2>&1; then
  udevadm control --reload-rules || true
  udevadm trigger --attr-match=idVendor=06f8 || true
fi
exit 0
