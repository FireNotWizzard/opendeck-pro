# Journal des versions

Format inspiré de [Keep a Changelog](https://keepachangelog.com/fr/1.1.0/), versions selon
[SemVer](https://semver.org/lang/fr/).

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
