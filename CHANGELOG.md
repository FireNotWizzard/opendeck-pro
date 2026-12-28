# Journal des versions

Format inspiré de [Keep a Changelog](https://keepachangelog.com/fr/1.1.0/), versions selon
[SemVer](https://semver.org/lang/fr/).

## [0.2.0] - 2026-12-28

### Mise à jour
- L'application prévient quand une nouvelle version existe et l'installe d'un clic, sans jamais couper un set.

### Contrôleurs
- Tous les contrôleurs sont pris en charge. DDJ-FLX4, DDJ-400, DDJ-200, DDJ-SB3 et DJControl Inpulse 200, 300 et 500
  marchent dès le branchement, comme le DJ Console Mk2.
- Pour tout autre modèle, un assistant vous fait bouger chaque commande une fois, même sans MIDI.
- Import des réglages Mixxx, et correction d'une seule commande sans tout refaire.
- Nouvelle page Contrôleurs : votre appareil, son réglage et sa carte son au même endroit.

### Son
- Cartes ASIO sous Windows, dont celles des contrôleurs : réaction plus vive, salle et casque sur la même carte.

### Interface
- Nouveau logo et nouvelles icônes.
- Tout est redessiné : plus sobre, plus lisible, avec les pochettes, les formes d'onde dans la liste, une platine plus
  grande et un mode jour refait. La grande bibliothèque (`²`) garde les decks sur une ligne.
- Les outils rares sont rangés dans les menus **Plus** et **…**, rien n'a été retiré.

### Mixer
- **Sync** cale tempo, temps et mesure d'un seul clic, attend la fin de l'analyse s'il le faut, et montre l'écart.
  **Caler tous les decks** le fait partout à la fois.
- **Accord** met deux morceaux dans la même tonalité, seul ou avec le Sync.
- 16 repères par morceau, pads Stems, métronome au casque.
- **Jam** : un synthé dont les touches suivent la tonalité du morceau, avec accords et arpège.

### Musique
- Import de VirtualDJ, Mixxx et Engine DJ, et collections trouvées toutes seules sur l'ordinateur et les clés USB.
- Votre serveur Navidrome, Jellyfin ou Subsonic dans la bibliothèque.
- Recherche par critères (`bpm:120-126 clé:~8A`), albums, santé de la bibliothèque et corrections annulables.
- Télécommande sur téléphone, par code QR.

## [0.1.0] - 2026-12-27

Première version publiée.

### Mixer
- 2 ou 4 decks : tempo de ±100 %, tonalité verrouillée, transposition de ±12 demi-tons, synchro simple ou au premier
  temps, quantification, boucles, roll, slicer, censure, slip, 8 hot cues, séquences de repères rejouables.
- Table de mixage 3 bandes, coupures, effet rapide par voie, limiteur, mesure crête, RMS et LUFS, gain automatique.
- 33 effets et 66 préréglages, chaînes par deck, master, micro, sampler et stems.
- Sampler de 4 × 16 pads et boîte à rythmes à 8 pistes.
- Stems : séparateur léger inclus, MDX-Net et HTDemucs téléchargeables, calcul autour de la tête de lecture.
- Platines à timecode, en relatif et en absolu, avec un signal libre fourni.

### Préparer
- Analyse locale : tempo fixe ou variable, grille, tonalité, énergie, phrases, volume perçu, empreinte.
- Bibliothèque : recherche, playlists intelligentes, doublons, rangement avec aperçu et annulation, dossiers surveillés.
- Import rekordbox, Traktor, Serato et M3U, export sur clé USB.
- Suggestions, Automix, et Timeline avec export hors temps réel.

### Partager
- Enregistrement en WAV, FLAC, Ogg, ou MP3 avec FFmpeg, feuille CUE et liste des morceaux.
- Diffusion Icecast et Shoutcast, visuels, vidéo, karaoké CDG, lumières Art-Net.
- Portail d'envoi par Wi-Fi, synchronisation chiffrée vers un dossier, WebDAV ou S3.

### Matériel
- Contrôleurs en HID et en MIDI, assistant de test et de calibration, simulateur.
- Tout contrôleur MIDI par apprentissage, avec scripts isolés.
- WASAPI, CoreAudio, ALSA et JACK, casque sur une deuxième carte, reprise après débranchement.

### Limites
- Contrôleurs, platines, cartes multivoies et cartes graphiques n'ont pas été essayés sur du vrai matériel :
  voir `docs/VALIDATION_REPORT.md`.
- Paquets non signés par un certificat payant.
