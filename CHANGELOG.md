# Journal des versions

Format inspiré de [Keep a Changelog](https://keepachangelog.com/fr/1.1.0/), versions selon
[SemVer](https://semver.org/lang/fr/).

## [0.2.0] - 2026-12-30

### Un nouvel écran
- **2-Deck Pro**, ouvert au départ : formes d'onde, decks, table et musique ensemble, avec **Automix**, **Sidelist**,
  **Proches**, **Infos** et **Paroles** à droite. Les autres vues restent dans le menu.
- Formes d'onde toujours visibles, colorées selon les graves, médiums et aigus, zoom de 2 à 32 mesures, phrases, voix, tempo
  tapé.
- Les commandes partent à l'appui, sans attendre le relâchement. **Quantize** est coupé au départ.
- Écran de chargement qui montre les vraies étapes, et **Démarrer sans attendre** s'il traîne.
- Icône sans fond, nette à toutes les tailles.

### Contrôleurs
- **Hercules DJControl Inpulse 200 MK2** : profil complet, flèches de calage, pads, voyants, test guidé pour corriger un
  bouton.
- Un fader ou un bouton tourné vite ne se fige plus. Trois façons de reprendre une position : immédiat, croisement, relatif.
- Flèches de calage à l'écran sur tous les decks, même sans contrôleur. Moniteur MIDI en direct.

### Mixer
- Frein vinyle, backspin et repères en boucle, aux pads, au clavier ou sur un contrôleur.
- Automix : ordre de la file, répétition, durée en mesures, mixer maintenant, passer.
- **Stems** : SCNet, Mel-RoFormer et MDX-Net, téléchargés en un clic, écoute A/B, échange entre decks. Sans modèle,
  l'application le dit et ne fait pas semblant.

### Musique
- Votre serveur Navidrome, Jellyfin, Subsonic ou WebDAV joue sans copie.
- Playlists Spotify, Deezer et SoundCloud reliées à vos fichiers, avec une liste d'achats pour les titres absents.
- Paroles `.lrc`, du fichier ou de LRCLIB si vous le demandez, sur la forme d'onde ou en karaoké.
- Dossiers de l'ordinateur, historique exportable, doublons et emplacement dans la fiche.
- Export vers Traktor, Serato et feuille CUE, import de feuilles CUE et de listes de titres.

### Solidité
- Mesures en direct en bas de l'écran, diagnostic anonyme plus complet.
- La barre du haut tient toujours dans la fenêtre.
- Une boucle abîmée ne peut plus envoyer la lecture hors du morceau.
- Le premier titre d'un enregistrement commence toujours à zéro dans la feuille CUE.
- Deux failles de `zbus` et `zvariant` corrigées par leur mise à jour.

## [0.1.0] - 2026-12-28

Première version publique.

### Mixer
- 2 ou 4 decks : tempo de ±100 %, tonalité verrouillée, transposition de ±12 demi-tons, quantification, boucles, roll,
  slicer, censure, slip, 16 repères par morceau, séquences de repères rejouables.
- **Sync** cale tempo, temps et mesure d'un seul clic, et montre l'écart. **Caler tous les decks** le fait partout à la
  fois. **Accord** met deux morceaux dans la même tonalité.
- Table de mixage 3 bandes, coupures, effet rapide par voie, limiteur, mesure crête, RMS et LUFS, gain automatique.
- 33 effets et 66 préréglages, chaînes par deck, master, micro, sampler et stems.
- Sampler de 4 × 16 pads, boîte à rythmes à 8 pistes, métronome au casque.
- **Jam** : un synthé dont les touches suivent la tonalité du morceau, avec accords et arpège.
- Stems : séparateur léger inclus, MDX-Net et HTDemucs téléchargeables, calcul autour de la tête de lecture.
- Platines à timecode, en relatif et en absolu, avec un signal libre fourni.

### Contrôleurs et son
- Tous les contrôleurs sont pris en charge. DDJ-FLX4, DDJ-400, DDJ-200, DDJ-SB3, DJControl Inpulse 200, 300 et 500 et
  DJ Console Mk2 marchent dès le branchement.
- Pour tout autre modèle, un assistant vous fait bouger chaque commande une fois, même sans MIDI.
- Import des réglages Mixxx, scripts isolés, simulateur.
- ASIO et WASAPI sous Windows, CoreAudio, ALSA et JACK, casque sur une deuxième carte, reprise après débranchement.

### Musique
- Analyse locale : tempo fixe ou variable, grille, tonalité, énergie, phrases, volume perçu, empreinte.
- Bibliothèque avec pochettes et formes d'onde, recherche par critères (`bpm:120-126 clé:~8A`), playlists intelligentes,
  albums, doublons, rangement et corrections annulables, dossiers surveillés.
- Import de rekordbox, Traktor, Serato, VirtualDJ, Mixxx, Engine DJ et M3U, export sur clé USB.
- Votre serveur Navidrome, Jellyfin ou Subsonic dans la bibliothèque.
- Suggestions, Automix, et Timeline avec export hors temps réel.

### Partager
- Enregistrement en WAV, FLAC, Ogg, ou MP3 avec FFmpeg, feuille CUE et liste des morceaux.
- Diffusion Icecast et Shoutcast, visuels, vidéo, karaoké CDG, lumières Art-Net.
- Télécommande sur téléphone par code QR, envoi de morceaux par Wi-Fi.
- Synchronisation chiffrée vers un dossier, WebDAV ou S3.

### Mise à jour
- L'application prévient quand une nouvelle version existe et l'installe d'un clic, sans jamais couper un set.

### Limites
- Contrôleurs, platines, pilotes ASIO, cartes multivoies et cartes graphiques n'ont pas été essayés sur du vrai matériel :
  voir `docs/VALIDATION_REPORT.md`.
- Paquets non signés par un certificat payant : Windows et macOS affichent un avertissement à l'installation.
