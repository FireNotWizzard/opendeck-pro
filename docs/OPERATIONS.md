# Exploitation

[Fichiers](#où-sont-mes-données) · [Sauvegardes](#sauvegardes) · [Ligne de commande](#ligne-de-commande) ·
[Mesures](#mesures-en-direct) · [Tâches de nuit](#tâches-de-nuit) · [Mise à jour](#mettre-à-jour-désinstaller) · [Publier](#publier-une-version) ·
[Problèmes](#problèmes-connus)

## Où sont mes données

| | Linux | macOS | Windows |
|---|---|---|---|
| Bibliothèque, réglages, modèles | `~/.local/share/opendeckpro` | `~/Library/Application Support/org.OpenDeck.OpenDeckPro` | `%APPDATA%\OpenDeck\OpenDeckPro\data` |
| Stems déjà calculés, morceaux lus en ligne | `~/.cache/opendeckpro` | `~/Library/Caches/org.OpenDeck.OpenDeckPro` | `%LOCALAPPDATA%\OpenDeck\OpenDeckPro\cache` |
| Journaux, sept jours | `…/opendeckpro/logs` | `…/org.OpenDeck.OpenDeckPro/logs` | `%LOCALAPPDATA%\OpenDeck\OpenDeckPro\data\logs` |
| Enregistrements, fichiers reçus | `Musique/OpenDeck` | `Musique/OpenDeck` | `Musique\OpenDeck` |

Vos morceaux ne sont jamais copiés, sauf ceux d'un serveur : le cache les garde pour les rejouer sans attendre.
Pour tout garder dans un seul dossier, sur une clé par exemple : `opendeck-pro --data-dir /chemin/dossier`.

Le cache des stems et celui des morceaux lus en ligne sont limités à 8 Go chacun, réglables. Les vider ne perd rien : les
stems seront recalculés, les morceaux redemandés au serveur.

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
opendeck-cli stems --install scnet                 # télécharge et essaie un modèle, puis prépare toute la bibliothèque
opendeck-cli stems --crate-name "Samedi"           # prépare les stems d'une playlist
opendeck-cli duplicates                            # cherche les doublons
opendeck-cli organize ~/Musique                    # aperçu du rangement
opendeck-cli organize ~/Musique --apply            # l'applique, organize-undo l'annule
opendeck-cli export-usb /media/moi/CLE "Samedi"    # clé USB
opendeck-cli backup                                # sauvegarde et contrôle d'intégrité
opendeck-cli diag --json > diagnostic.json         # rapport anonyme et autotest
opendeck-cli controller models                     # contrôleurs reconnus d'office
opendeck-cli controller monitor --seconds 30       # montre ce que le contrôleur envoie
```
`--json` donne un résultat lisible par un programme, `--help` détaille chaque commande. Le code de sortie est non nul en
cas d'échec.

## Mesures en direct
Le voyant en haut à droite ouvre l'état du son. **Mesures en direct** garde une bande en bas de tous les écrans : latence,
délai entre un pad et le son, carte son, calcul audio, coupures, processeur, mémoire, analyse, débit MIDI et messages
perdus. **Diagnostic** montre les mêmes mesures dans le temps, teste la chaîne audio et exporte un rapport anonyme.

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
Quand une version plus récente existe, l'application affiche **Mettre à jour** au démarrage. Un clic la télécharge,
vérifie sa signature, l'installe et relance l'application. Si la musique joue ou qu'un enregistrement tourne, elle attend
que vous ayez fini. Bibliothèque et réglages sont conservés, et la base est sauvegardée à chaque fermeture.

- L'accord est demandé une fois. Il se change dans *Réglages, À propos*, où l'on peut aussi chercher tout de suite.
- La version 0.1.0 n'a pas cette fonction : installez la suivante à la main, par-dessus.
- Paquet `.deb` : le système demande votre mot de passe. AppImage : le fichier doit être dans un dossier où vous pouvez
  écrire.
- Une copie compilée à la main ne se met pas à jour seule.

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

### ASIO
Inclus d'office dans la version Windows 64 bits, sans option ni kit à installer : `crates/audio-engine/src/asio` parle
directement aux pilotes présents sur l'ordinateur. Le kit de Steinberg, proposé sous GPLv3 ou contrat propriétaire, n'est ni
utilisé ni nécessaire, et le projet reste sous MIT. ASIO est une marque déposée de Steinberg Media Technologies GmbH.

Les pilotes 32 bits ne sont pas accessibles à une application 64 bits, chez nous comme ailleurs.

## Publier une version
Il n'y a rien à faire : **chaque changement de l'application fusionné dans `main` publie une version**. GitHub Actions
rejoue tous les contrôles, construit et signe les paquets Linux, Windows et macOS (Apple Silicon et Intel), installe et
lance chacun d'eux, l'arrête brutalement et le relance (`scripts/try-packages.sh`), puis crée la publication et le fichier
`latest.json` que l'application lit. Compter environ 40 minutes. Si un contrôle échoue, rien n'est publié.

- **Numéro** : le dernier chiffre avance tout seul (0.1.0, 0.1.1, 0.1.2…). Pour passer à 0.2.0,
  `node scripts/version.mjs set 0.2.0`, avec une section `## [0.2.0]` dans `CHANGELOG.md` si vous voulez des nouveautés
  rédigées. Sinon elles viennent des sujets des commits `feat:`, `fix:`, `perf:` et `sec:`.
- **Ne publient rien** : les changements de documentation, de workflows ou de parcours Playwright.
- **Plusieurs changements rapprochés** : celui en cours va au bout, les suivants sont regroupés dans une seule version.
- **Pas de Mac libre chez GitHub** : le travail est annulé au bout de 15 minutes, et *Reprise* le relance seul, jusqu'à
  onze fois. La publication sort simplement plus tard.
- **Fabriquer sans publier** : lancez *Publication* à la main, pour un seul système si vous voulez.

### Économiser les minutes GitHub
GitHub Actions est gratuit et illimité sur un dépôt public. Sur un dépôt privé, une publication coûte environ 1,40 $ des 12 $
offerts chaque mois, surtout à cause de macOS, et l'application ne pourrait plus lire les nouvelles versions.

Dans les deux cas, on ne lance que l'utile :
- envoyer une branche ne lance rien : `./scripts/verify-local.sh` (`.\scripts\verify-local.ps1` sous Windows) fait les mêmes
  contrôles sur place, `--rapide` avant chaque commit ;
- les contrôles tournent sur une demande de fusion vers `main` prête à relire, sur une étiquette `v*`, ou à la main. Un nouvel
  envoi annule le précédent, et un brouillon ou un changement de documentation ne lance rien ;
- Windows, macOS et les parcours de l'interface attendent que les contrôles rapides soient verts ;
- un commit déjà contrôlé en entier sur sa demande de fusion n'est pas recontrôlé avant d'être publié ;
- compilations, paquets pnpm et navigateur d'essai sont gardés en cache d'une fois sur l'autre.

La consommation se lit sur GitHub dans *Settings, Billing and licensing*.

### Clé de signature
Les paquets sont signés avec une clé rangée dans les secrets du dépôt (*Settings, Secrets and variables, Actions*), sous le
nom `TAURI_SIGNING_PRIVATE_KEY`. La clé publique correspondante est dans `tauri.conf.json`.

**Gardez une copie de cette clé** dans un gestionnaire de mots de passe. Perdue, les applications installées refuseraient
toute nouvelle version, et il faudrait les réinstaller à la main. Volée, elle permettrait de signer de fausses mises à
jour : changez-la avec `pnpm tauri signer generate`, puis publiez une version à installer à la main.

Elle vit dans un fichier texte **hors du dossier du projet**. Un script la range sans jamais l'afficher, après avoir vérifié
que c'est bien celle de l'application :

| | Windows | Linux, macOS |
|---|---|---|
| Vérifier la clé | `.\scripts\import-signing-key.ps1 C:\cle.txt` | `./scripts/import-signing-key.sh ~/cle.txt` |
| La ranger sur GitHub | `… C:\cle.txt -GitHub` | `… ~/cle.txt --github` |
| Signer sur cette machine | `… C:\cle.txt -Session`, puis `.\scripts\build-release.ps1` | `… ~/cle.txt --run ./scripts/build-release.sh` |

Une clé protégée par un mot de passe demande aussi `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`, variable locale ou secret GitHub.
**Sans clé, tout se compile et fonctionne** : seuls les fichiers de mise à jour ne sont pas produits. `.gitignore`, le crochet
Git et `gitleaks` refusent chacun qu'une clé entre dans l'historique.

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
