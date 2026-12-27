# Exploitation

[Fichiers](#où-sont-mes-données) · [Sauvegardes](#sauvegardes) · [Ligne de commande](#ligne-de-commande) ·
[Tâches de nuit](#tâches-de-nuit) · [Mise à jour](#mettre-à-jour-désinstaller) · [Publier](#publier-une-version) ·
[Problèmes](#problèmes-connus)

## Où sont mes données

| | Linux | macOS | Windows |
|---|---|---|---|
| Bibliothèque, réglages, modèles | `~/.local/share/opendeckpro` | `~/Library/Application Support/org.OpenDeck.OpenDeckPro` | `%APPDATA%\OpenDeck\OpenDeckPro\data` |
| Stems déjà calculés | `~/.cache/opendeckpro` | `~/Library/Caches/org.OpenDeck.OpenDeckPro` | `%LOCALAPPDATA%\OpenDeck\OpenDeckPro\cache` |
| Journaux, sept jours | `…/opendeckpro/logs` | `…/org.OpenDeck.OpenDeckPro/logs` | `%LOCALAPPDATA%\OpenDeck\OpenDeckPro\data\logs` |
| Enregistrements, fichiers reçus | `Musique/OpenDeck` | `Musique/OpenDeck` | `Musique\OpenDeck` |

Vos morceaux ne sont jamais copiés. Pour tout garder dans un seul dossier, sur une clé par exemple :
`opendeck-pro --data-dir /chemin/dossier`.

Le cache des stems est limité à 8 Go, réglable. Le vider ne perd rien : les stems seront recalculés.

## Sauvegardes
La base est copiée et vérifiée à chaque démarrage, dans `sauvegardes/`. Les dix dernières sont gardées. Pour revenir en
arrière :
1. Fermez OpenDeck Pro.
2. Copiez la sauvegarde voulue à côté de `bibliotheque.db`, sous le nom `restauration.db`.
3. Relancez. La base est remplacée, et l'ancienne est gardée dans `sauvegardes/` sous `avant-restauration-….db`.

Les sauvegardes ne contiennent pas les fichiers audio.

## Ligne de commande
`opendeck-cli` est installé avec l'application : dans le `PATH` avec le paquet `.deb`, à côté de l'exécutable sous
Windows, dans `OpenDeck Pro.app/Contents/MacOS` sous macOS. Il utilise la même bibliothèque.

```bash
opendeck-cli analyze ~/Musique                     # importe puis analyse
opendeck-cli stems --crate-name "Samedi"           # prépare les stems d'une playlist
opendeck-cli duplicates                            # cherche les doublons
opendeck-cli organize ~/Musique                    # aperçu du rangement
opendeck-cli organize ~/Musique --apply            # l'applique, organize-undo l'annule
opendeck-cli export-usb /media/moi/CLE "Samedi"    # clé USB
opendeck-cli backup                                # sauvegarde et contrôle d'intégrité
opendeck-cli diag --json > diagnostic.json         # rapport anonyme et autotest
opendeck-cli mk2 monitor --seconds 30              # montre ce que le Mk2 envoie
```
`--json` donne un résultat lisible par un programme, `--help` détaille chaque commande. Le code de sortie est non nul en
cas d'échec.

## Tâches de nuit

### Linux, avec systemd
```bash
mkdir -p ~/.config/systemd/user
cp deploy/linux/opendeck-analyze.{service,timer} ~/.config/systemd/user/
echo 'OPENDECK_MUSIC=/home/moi/Musique' > ~/.config/opendeck-analyze.env   # facultatif, sans espace dans le chemin
systemctl --user daemon-reload
systemctl --user enable --now opendeck-analyze.timer
journalctl --user -u opendeck-analyze     # résultat
```
Chaque nuit vers 4 h, sans réseau, en priorité basse, et jamais si l'application est ouverte.

### Ailleurs
- **cron** : `0 4 * * * nice opendeck-cli analyze "$HOME/Musique" && opendeck-cli backup`
- **Windows** : Planificateur de tâches, programme `opendeck-cli.exe`, arguments `analyze "C:\Users\moi\Music"`.

L'application analyse aussi d'elle-même quand aucun deck ne joue.

## Mettre à jour, désinstaller
Installez le nouveau paquet par-dessus l'ancien : la bibliothèque est conservée et mise à niveau. L'application ne
cherche pas de mise à jour, puisqu'elle ne se connecte à rien sans vous.

| | Désinstaller |
|---|---|
| Debian, Ubuntu | `sudo apt remove open-deck-pro` |
| AppImage | Supprimez le fichier, puis `./deploy/linux/install-udev.sh --uninstall` |
| Windows | Paramètres, Applications |
| macOS | Glissez l'application dans la corbeille |

Vos données restent en place : supprimez les dossiers du premier tableau pour les effacer.

## Compiler les paquets
```bash
./scripts/build-release.sh                              # tout ce que la plateforme sait faire
./scripts/build-release.sh --bundles deb                # un seul format
powershell -ExecutionPolicy Bypass -File scripts\build-release.ps1
```
Le résultat est dans `release/`, avec les sommes SHA-256. Chaque système construit ses propres paquets. Dépendances
verrouillées, date du commit et chemins neutres : deux compilations du même commit avec les mêmes outils donnent les
mêmes exécutables (voir le [rapport](VALIDATION_REPORT.md)).

### Options audio
| Option Cargo | Effet | Condition |
|---|---|---|
| `pipewire` | Sorties PipeWire natives | En-têtes de `libpipewire` 0.3.53 ou plus, et `clang` |
| `asio` | Sorties ASIO sous Windows | Voir ci-dessous |

### ASIO
Le kit de Steinberg est proposé sous GPLv3 ou sous contrat propriétaire. Un paquet qui le contient ne pourrait plus être
distribué sous MIT : il est donc absent des nôtres. Pour votre usage personnel, installez LLVM, puis :
```powershell
$env:CPAL_ASIO_DIR = 'C:\ASIOSDK'      # sinon le kit est téléchargé chez Steinberg
$env:LIBCLANG_PATH = 'C:\Program Files\LLVM\bin'
pnpm tauri build -- --features asio
```
Cette voie n'a pas été testée par le projet.

## Publier une version
1. Mettez la même version dans `Cargo.toml`, `package.json` et `apps/desktop/package.json`, puis lancez
   `cargo check` pour mettre à jour `Cargo.lock`.
2. Ajoutez la section `## [x.y.z]` dans `CHANGELOG.md`.
3. `just check && just test && just e2e && just audit`
4. `git tag vx.y.z && git push origin vx.y.z`, ou sur GitHub : *Releases*, *Draft a new release*, étiquette `vx.y.z`
   sur `main`, *Publish release*. Les paquets s'y ajoutent une demi-heure plus tard.

GitHub Actions rejoue tous les contrôles, construit Linux, Windows et macOS (Apple Silicon et Intel), puis crée la
publication. Chaque paquet est installé, lancé, arrêté brutalement puis relancé (`scripts/try-packages.sh`), celui des Mac
Intel à travers Rosetta. Si un contrôle échoue, rien n'est publié. Lancer *Publication* à la main construit les paquets
sans rien publier, pour un seul système si vous voulez.

Sur un dépôt **privé**, les minutes GitHub Actions sont comptées, et celles de Windows et de macOS valent plus. Les
tests sur ces systèmes ne tournent donc que sur les demandes de fusion et avant une publication. Une publication complète
compte pour environ 270 minutes. Sur un dépôt public, elles sont gratuites.

## Problèmes connus

### Fenêtre blanche ou lente sous Linux
Le pilote NVIDIA et WebKitGTK s'entendent parfois mal. Lancez :
```bash
WEBKIT_DISABLE_DMABUF_RENDERER=1 opendeck-pro
```

### L'AppImage ne se lance pas
Il lui manque FUSE. Installez `libfuse2` (ou `libfuse2t64`), ou lancez-la avec `--appimage-extract-and-run`.

### Mot de passe demandé à chaque démarrage
Aucun trousseau n'est ouvert. Sous Linux, installez et déverrouillez GNOME Keyring ou KWallet.

### Un problème difficile à cerner
```bash
OPENDECK_LOG=debug opendeck-pro
```
Puis joignez le diagnostic exporté et le journal du jour. Ils ne contiennent ni chemin, ni titre.
