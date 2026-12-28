<h1>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/opendeck-logo-dark.svg">
    <img src="assets/brand/opendeck-logo-light.svg" alt="OpenDeck Pro" width="420">
  </picture>
</h1>

Application DJ libre pour Linux, Windows et macOS. Tout se passe sur votre ordinateur : pas de compte, pas
d'abonnement, pas de télémétrie, pas de DRM.

![Vue 2 decks](docs/images/deux-decks.jpg)

- **2 ou 4 decks** : Sync en un clic (tempo, temps et mesure), accord des tonalités, transposition, boucles, roll,
  slicer, censure, slip, 16 repères, séquences de repères
- **Stems** : voix, batterie, basse et mélodie, coupées ou traitées séparément, sans rien envoyer sur internet
- **Effets, sampler, motifs rythmiques**, synthé **Jam** toujours dans la tonalité, métronome, limiteur, mesure LUFS
- **Bibliothèque** : tempo, tonalité Camelot, énergie, phrases, pochettes, playlists intelligentes, recherche par
  critères, doublons, corrections et rangement annulables
- **Import** rekordbox, Traktor, Serato, VirtualDJ, Mixxx, Engine DJ et M3U
- **Votre serveur** Navidrome, Jellyfin ou Subsonic, et une **télécommande** sur téléphone
- **Automix et suggestions** selon tonalité, tempo et énergie
- **Timeline** pour monter un mix et l'exporter plus vite que le temps réel
- **Enregistrement** avec feuille CUE, diffusion Icecast et Shoutcast, visuels, vidéo, karaoké CDG, lumières Art-Net
- **Hercules DJ Console Mk2** reconnu sans réglage, tout autre contrôleur MIDI par apprentissage, platines à timecode

## Installer

Prenez le paquet de votre système dans
[les versions publiées](https://github.com/FireNotWizzard/opendeck-pro/releases).

| Système | Fichier | Comment |
|---|---|---|
| Ubuntu, Debian, Mint | `.deb` | `sudo apt install ./OpenDeck-Pro_*.deb` (accès au Mk2 inclus) |
| Autre Linux | `.AppImage` | `chmod +x OpenDeck-Pro_*.AppImage`, puis double-clic |
| Windows 10, 11 | `-setup.exe` ou `.msi` | Double-clic. SmartScreen : *Informations complémentaires*, *Exécuter quand même* |
| macOS 11 et suivants | `.dmg` (`aarch64` : Apple Silicon, `x64` : Intel) | Glissez dans Applications. Au premier lancement : *Réglages Système, Confidentialité et sécurité, Ouvrir quand même* |

Les avertissements de Windows et de macOS viennent de l'absence de certificat payant. Comparez la somme avec
`SHA256SUMS` pour vérifier que le fichier est intact.

Ensuite, l'application **se met à jour d'un clic** : elle prévient quand une version plus récente existe, si vous
l'acceptez.

**FFmpeg** est facultatif : il sert à l'export MP3, à la vidéo et aux formats rares.

## Premiers pas
1. **Ajouter ma musique** : choisissez un dossier. Les fichiers restent où ils sont, l'analyse démarre seule.
2. Réglages, **Audio** : choisissez la carte son, puis les sorties salle et casque.
3. Glissez un morceau sur chaque deck, lancez le premier, cliquez **Sync** sur le second, déplacez le crossfader.

Suite dans le [guide d'utilisation](docs/USER_GUIDE.md).

## Compiler
```bash
git clone https://github.com/FireNotWizzard/opendeck-pro && cd opendeck-pro
./scripts/setup.sh              # Windows : powershell -ExecutionPolicy Bypass -File scripts\setup.ps1
./scripts/dev.sh                # application de bureau
./scripts/dev.sh web            # dans un navigateur, vrai moteur, sans carte son
./scripts/build-release.sh      # paquets dans release/
```
Il faut Rust, Node 22, un compilateur C++ et CMake : le script les installe avec votre accord.

## Tester
Avec [just](https://just.systems) :
```bash
just check       # format, clippy, types, style
just test        # moteur, analyse, bibliothèque, Mk2 simulé, interface
just e2e         # parcours complets dans un navigateur, contre le vrai moteur
just endurance   # quatre decks, effets, enregistrement et analyse pendant 30 minutes
```

## Documentation
| | |
|---|---|
| [Utiliser](docs/USER_GUIDE.md) | Toutes les fonctions, raccourcis, dépannage |
| [Hercules Mk2](docs/HARDWARE_MK2.md) | Branchement, correspondance des boutons, calibration |
| [Exploiter](docs/OPERATIONS.md) | Fichiers, sauvegardes, ligne de commande, tâches de nuit, publication |
| [Sécurité](docs/SECURITY.md) | Menaces, protections, signalement |
| [Validation](docs/VALIDATION_REPORT.md) | Ce qui est prouvé, ce qui reste à essayer sur du vrai matériel |
| [Architecture](ARCHITECTURE.md) | Organisation du code |

## Limites connues
- Le Mk2, les cartes son multivoies, les platines à timecode et les cartes graphiques n'ont été testés qu'en
  simulation. Le [rapport de validation](docs/VALIDATION_REPORT.md) dit précisément quoi.
- Le séparateur de stems inclus est léger et approximatif. Les modèles neuronaux se téléchargent dans les réglages.
- ASIO n'est pas dans les paquets Windows, pour une raison de licence : WASAPI est utilisé.

## Licence
[MIT](LICENSE). Les licences des composants sont dans `LICENCES-TIERCES.txt`, fourni avec chaque paquet.
Serato, Traktor, rekordbox, VirtualDJ et Hercules sont des marques de leurs propriétaires, sans lien avec ce projet.
