<h1>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/opendeck-logo-dark.svg">
    <img src="assets/brand/opendeck-logo-light.svg" alt="OpenDeck Pro" width="420">
  </picture>
</h1>

Application DJ libre pour Linux, Windows et macOS. Tout se passe sur votre ordinateur : pas de compte, pas
d'abonnement, pas de télémétrie, pas de DRM.

![Écran 2-Deck Pro](docs/images/deux-decks-pro.jpg)

- **Un écran « 2-Deck Pro »** : formes d'onde en couleurs, decks, table, musique, Automix, paroles et suggestions, sans
  changer de page. Vues à 4 decks, pads, stems, préparation et timeline à côté
- **2 ou 4 decks** : Sync en un clic (tempo, temps et mesure), accord des tonalités, transposition, boucles, roll,
  slicer, censure, slip, frein vinyle, backspin, 16 repères, séquences de repères
- **Stems** : voix, batterie, basse et mélodie, coupées ou traitées séparément, sans rien envoyer sur internet
- **Effets, sampler, motifs rythmiques**, synthé **Jam** toujours dans la tonalité, métronome, limiteur, mesure LUFS
- **Bibliothèque** : tempo, tonalité Camelot, énergie, phrases, pochettes, playlists intelligentes, recherche par
  critères, doublons, corrections et rangement annulables
- **Import** rekordbox, Traktor, Serato, VirtualDJ, Mixxx, Engine DJ, M3U et CUE, **export** vers rekordbox, Traktor et
  Serato
- **Vos serveurs** Navidrome, Jellyfin, Subsonic ou Nextcloud, joués sans copie, et une **télécommande** sur téléphone
- **Playlists Spotify, Deezer et SoundCloud** reliées à vos fichiers, avec la liste des titres à acheter
  ([ce que chaque service permet](docs/SOURCES.md))
- **Automix et suggestions** selon tonalité, tempo, énergie et vos soirées passées
- **Paroles** synchronisées, sur la forme d'onde ou en karaoké plein écran
- **Timeline** pour monter un mix et l'exporter plus vite que le temps réel
- **Enregistrement** avec feuille CUE, un fichier par morceau au choix, diffusion Icecast et Shoutcast, visuels, vidéo,
  karaoké CDG, lumières Art-Net
- **Tous les contrôleurs DJ**, MIDI ou USB : les modèles courants marchent dès le branchement, un assistant configure les
  autres. L'[Inpulse 200 MK2](docs/HARDWARE_INPULSE_200_MK2.md) a son profil complet. Platines à timecode
- **Carte son du contrôleur** en un clic, ASIO compris sous Windows

## Installer

Prenez le paquet de votre système dans
[les versions publiées](https://github.com/FireNotWizzard/opendeck-pro/releases).

| Système | Fichier | Comment |
|---|---|---|
| Ubuntu, Debian, Mint | `.deb` | `sudo apt install ./OpenDeck-Pro_*.deb` (accès USB aux contrôleurs inclus) |
| Autre Linux | `.AppImage` | `chmod +x OpenDeck-Pro_*.AppImage`, puis double-clic |
| Windows 10, 11 | `-setup.exe` ou `.msi` | Double-clic. SmartScreen : *Informations complémentaires*, *Exécuter quand même* |
| macOS 11 et suivants | `.dmg` (`aarch64` : Apple Silicon, `x64` : Intel) | Glissez dans Applications. Au premier lancement : *Réglages Système, Confidentialité et sécurité, Ouvrir quand même* |

Les avertissements de Windows et de macOS viennent de l'absence de certificat payant. Comparez la somme avec
`SHA256SUMS` pour vérifier que le fichier est intact.

Ensuite, l'application **se met à jour d'un clic** : elle prévient quand une version plus récente existe, si vous
l'acceptez.

**Ancienne icône encore affichée après une mise à jour ?** C'est le cache du système, pas l'application :

- Windows : touches `Windows` + `R`, tapez `ie4uinit.exe -show`, Entrée ;
- macOS : `killall Finder Dock` dans le Terminal ;
- Linux : `sudo gtk-update-icon-cache -f /usr/share/icons/hicolor`.

**FFmpeg** est facultatif : il sert à l'export MP3, à la vidéo et aux formats rares.

## Premiers pas
1. **Ajouter ma musique** : choisissez un dossier. Les fichiers restent où ils sont, l'analyse démarre seule.
2. Réglages, **Contrôleurs** : branchez le vôtre, il est reconnu ou l'assistant vous guide. Sa carte son est proposée là.
3. Sans contrôleur : Réglages, **Audio**, choisissez la carte son, puis les sorties salle et casque.
4. Glissez un morceau sur chaque deck, lancez le premier, cliquez **Sync** sur le second, déplacez le crossfader.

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
just test        # moteur, analyse, bibliothèque, contrôleurs simulés, interface
just e2e         # parcours complets dans un navigateur, contre le vrai moteur
just endurance   # quatre decks, effets, enregistrement et analyse pendant 30 minutes
```

## Documentation
| | |
|---|---|
| [Utiliser](docs/USER_GUIDE.md) | Toutes les fonctions, raccourcis, dépannage |
| [Contrôleurs](docs/CONTROLLERS.md) | Modèles reconnus, configurer n'importe quel autre, carte son |
| [Exploiter](docs/OPERATIONS.md) | Fichiers, sauvegardes, ligne de commande, tâches de nuit, publication |
| [Sécurité](docs/SECURITY.md) | Menaces, protections, signalement |
| [Validation](docs/VALIDATION_REPORT.md) | Ce qui est prouvé, ce qui reste à essayer sur du vrai matériel |
| [Architecture](ARCHITECTURE.md) | Organisation du code |

## Limites connues
- Les contrôleurs, l'ASIO, les cartes son multivoies, les platines à timecode et les cartes graphiques n'ont été testés
  qu'en simulation. Le [rapport de validation](docs/VALIDATION_REPORT.md) dit précisément quoi.
- La séparation de stems demande un modèle, téléchargé une fois en un clic. Sans lui, rien n'est séparé.
- Un contrôleur sans MIDI se configure comme les autres, mais ses voyants restent éteints.

## Licence
[MIT](LICENSE). Les licences des composants sont dans `LICENCES-TIERCES.txt`, fourni avec chaque paquet.
ASIO est une marque déposée de Steinberg Media Technologies GmbH. Serato, Traktor, rekordbox, VirtualDJ, Pioneer DJ,
Hercules et les autres noms cités sont des marques de leurs propriétaires, sans lien avec ce projet.
