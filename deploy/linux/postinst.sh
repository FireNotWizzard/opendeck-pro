#!/bin/sh
# Après installation du paquet : un contrôleur déjà branché devient accessible sans redémarrer.
set -e
if command -v udevadm >/dev/null 2>&1; then
  udevadm control --reload-rules || true
  udevadm trigger --subsystem-match=hidraw || true
fi
exit 0
