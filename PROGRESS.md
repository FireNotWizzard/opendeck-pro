# Journal d'avancement

## Phase 0 : socle (terminée)
- Monorepo Cargo + pnpm, licence MIT, règles de style, `.gitignore` strict.

## Phase 1 : moteur audio (terminée)
- 4 decks, tempo ±100 %, keylock Signalsmith Stretch, ±12 demi-tons, synchro simple et intelligente, quantification,
  boucles, roll, slicer, censor, slip, Flip, stems, FX (33 algorithmes, 66 presets), sampler 16 × 4, séquenceur
  8 pistes, micro, talkover, limiteur, LUFS, DVS, enregistrement découpé, timeline hors ligne, cartes son.
- Preuves : 68 tests. 0 allocation Rust ou C++ dans le rappel audio, 4 decks étirés + 12 effets ≈ 10 % de charge
  moyenne d'un cœur de la machine de développement.

### Problèmes trouvés par les tests et corrigés
- Le point CUE glissait de 5 ms à chaque relâchement : le fondu d'arrêt continuait de lire après le saut.
- Un repositionnement du time-stretch coûte ≈ 0,9 ms : quatre decks sautant ensemble pouvaient dépasser le tampon.
  Ils sont désormais étalés, un par rappel.
- Nombres dénormalisés dans les queues de réverbération : mode FTZ/DAZ activé pendant le rappel.

## Phase 2 : analyse et bibliothèque (terminée)
- Analyse : tempo fixe et variable, tonalité, phrases, énergie, LUFS, empreinte, formes d'onde 3 bandes.
- SQLite avec recherche plein texte, crates intelligentes imbriquées, doublons (exacts et réencodés), rangement par
  modèle avec aperçu, annulation et reprise après coupure, imports rekordbox/Traktor/Serato/M3U, export USB vérifié.

## Phase 3 : contrôleurs (terminée côté logiciel)
- Premier pilote dédié en HID et en MIDI (`crates/hardware/profiles/hercules-mk2.json`), voyants, simulateur au
  niveau des octets, MIDI Learn, profils JSON et scripts Rhai en bac à sable, règles udev.
- Reste à faire sur un vrai boîtier : voir `docs/VALIDATION_REPORT.md`.

## Séparation de stems (terminée)
- SCNet, SCNet-large, Mel-RoFormer et MDX-Net, tous sous licence MIT, par ONNX Runtime téléchargé à la demande avec
  SHA-256. Cache LRU, calcul prioritaire autour de la tête de lecture, qualité maximale pour les morceaux préparés.
- Rééchantillonnage exact vers 44,1 kHz et retour, raccords en cosinus surélevé de 25 ou 50 % à poids normalisés, test
  automatique : la somme des stems redonne le morceau.
- Aucun repli silencieux : modèle et accélérateur réels toujours affichés, modèle absent annoncé, essai de vitesse à
  l'installation.
- Par deck : volume, égaliseur, coupure, solo et effets par stem, écoute A/B, StemSwap entre decks.

## Cœur applicatif (terminé)
- `crates/app-core` relie tout : requêtes typées, événements, automix, suggestions, sampler, enregistrement,
  Icecast/Shoutcast, timeline, vidéo, karaoké, Art-Net, synchronisation chiffrée, portail Wi-Fi, diagnostic.
- Preuves : 18 tests qui pilotent l'application complète en temps réel sur une sortie virtuelle, dont chaque geste
  du contrôleur simulé en HID et en MIDI avec vérification de l'état du moteur.

### Problèmes trouvés par ces tests et corrigés
- Les hot cues posés depuis un contrôleur n'étaient pas enregistrés en base (version jamais publiée par le moteur).
- Plusieurs crans d'encodeur reçus dans le même bloc audio n'en faisaient qu'un : commandes relatives ajoutées.
- Les fichiers M4A/MP4 étaient refusés, leur premier octet nul étant pris pour du bourrage.
- L'automix et la timeline lisaient « début du silence final » comme une durée et enchaînaient trop tôt.
- La purge des sessions vides supprimait celle qui venait d'être ouverte.
- Les flux Ogg enchaînés s'arrêtaient au premier titre.

## Phase 4 : interface (terminée)
- `apps/desktop/src` : React 19, une feuille de style, aucune dépendance graphique. Sept dispositions (2 decks, 4 decks,
  Pads, Stems, Préparation, Timeline, Diagnostic), français et anglais, mode jour, palette `Ctrl+K`, raccourcis modifiables.
- Formes d'onde WebGL2 (repli Canvas), prolongées entre deux instantanés du moteur pour rester fluides.
- Phase 5 intégrée au passage : effets, sampler, motifs, roue Camelot, radar, Automix, enregistrement, micro, Timeline
  avec courbes, fenêtre de visuels, karaoké, vidéo, contrôleur virtuel et assistant de calibration.
- La même interface tourne dans un navigateur, branchée sur le vrai moteur par `opendeck-cli serve`.
- Preuves : 35 tests Vitest, ESLint et TypeScript stricts, contrat MIDI Learn vérifié des deux côtés
  (`crates/hardware/tests/ui-actions.json`), revue à l'image de chaque écran.

## Application de bureau et parcours complets (terminés)
- `apps/desktop/src-tauri` : fenêtre créée par le code, CSP stricte, sept commandes, instance unique, veille bloquée pendant la
  lecture, confirmation avant de fermer pendant un set.
- 19 parcours Playwright contre le vrai moteur, dont la calibration complète en HID et en MIDI.

## Phase 7 : durcissement (terminée)
- Fuzzing des fichiers, des playlists et des commandes, endurance de 25 minutes sans coupure, vraie sortie JACK testée avec
  débranchement, audits de dépendances, de licences et de secrets.

### Problèmes trouvés et corrigés
- Un en-tête RIFF piégé faisait paniquer Symphonia : les décodeurs tiers sont isolés.
- Un WAV flottant contenant NaN ou l'infini arrivait jusqu'au moteur : échantillons neutralisés à la lecture.
- Huit avis de sécurité sur `zip` 7 : passage à `zip` 9. `chrono` remplacé par `jiff`.
- La fenêtre des visuels pouvait envoyer n'importe quelle commande : elle ne peut plus que lire.
- La règle udev passait trop tard pour `uaccess` : installée sous le numéro 69.

## Phase 8 : livraison (terminée)
- Scripts Linux, macOS et Windows, `justfile`, crochet Git, analyse de nuit par systemd.
- Intégration continue et publication GitHub, guides en français, rapport de validation.
- Rien n'est publié sans que chaque paquet ait été installé, lancé, arrêté brutalement puis relancé.

### Problèmes trouvés en passant sur de vraies machines macOS et Windows, et corrigés
- Arrêt brutal quand la recherche de contrôleurs redémarrait : le gestionnaire HID de macOS reste attaché au premier fil
  qui l'utilise. Un seul fil, permanent, sert maintenant toutes les recherches et referme les appareils avant de rendre
  la main.
- L'historique et le titre diffusé comptaient des tours de boucle au lieu du temps écoulé : trois fois trop lents quand le
  système réveille les fils en retard.
- Le test « même tempo » appliquait la vitesse deux fois et ne passait que par chance.
- Passage sous AddressSanitizer : une lecture d'un élément après une table constante dans l'encodeur Vorbis tiers
  (`psy.c`), dont la valeur est multipliée par zéro. Sans effet, laissée telle quelle.
- Windows : les chemins rangés recevaient le préfixe `\\?\`, que rekordbox et Traktor ne lisent pas, et les crates Serato du
  disque système perdaient leur lettre de lecteur.
- L'assistant de calibration laissait des traces : tempo décalé, repères posés. La console ne fait plus rien
  d'autre pendant le test, et reprend la main seule après une minute sans étape franchie.
- Sans signature locale, macOS aurait annoncé une application « endommagée » sur Apple Silicon.
- Écrans de portables (1366 × 768) : la fenêtre dépassait de l'écran et le bouton « Ajouter un dossier » était caché. Elle
  s'ajuste maintenant à l'écran, avec des formes d'onde moins hautes.
- Le `.dmg` demandait d'accepter la licence avant de s'ouvrir : la licence est maintenant un simple fichier du paquet.
- Windows : si WebView2 restait figé après un arrêt, l'application ne s'ouvrait plus. Elle passe maintenant sur un dossier
  de secours au bout de quelques secondes. Après une vraie panne ou une fermeture normale, WebView2 se libère seul : mesuré.

## Interface 2 et fonctions des autres logiciels (terminées)
- Interface redessinée : jetons de couleur neutres, police Geist, plateau à pochette, bibliothèque avec vignettes et formes
  d'onde, menus pour les outils rares, revue à l'image de 1080 à 1920 pixels, de jour et de nuit.
- Moteur : Sync complet en un clic, qui attend l'analyse et publie son écart, synthé Jam, métronome, 16 repères.
- Bibliothèque : lecteurs VirtualDJ, Mixxx et Engine DJ, détection des collections, recherche par critères, albums, santé et
  corrections annulables. Serveurs Subsonic et Jellyfin. Télécommande sur téléphone.
- Preuves : 25 parcours Playwright, dont le Sync mesuré, la télécommande pilotée depuis un second navigateur et un serveur
  Subsonic local ; bases étrangères fabriquées d'après leurs structures publiées.

### Problèmes trouvés par ces tests et corrigés
- En Sync, le moteur luttait contre les touches − et + : le deck ne bougeait pas. Le décalage voulu est maintenant gardé.
- L'écart affiché sous SYNC comptait au temps près : après un saut d'un temps, le bouton se disait calé et un clic coupait
  le Sync. Il compte maintenant dans la mesure, et le clic recale, à l'écran, sur le contrôleur et sur le téléphone.
- L'accord des tonalités pouvait transposer un morceau de cinq demi-tons : deux suffisent toujours.

## Mise à jour intégrée et publication continue (terminées)
- L'application demande une fois si elle peut chercher les nouvelles versions, puis affiche **Mettre à jour** : téléchargement,
  signature vérifiée, installation, redémarrage. Jamais pendant qu'un morceau joue.
- Chaque changement de l'application fusionné dans `main` publie une version signée et le fichier que l'application lit.
- Preuves : 6 tests de l'interface, mises à jour réelles d'une AppImage et d'un `.deb`, refus d'un paquet modifié et d'une
  ancienne version déguisée. L'essai automatique sous Windows est écrit, et tournera à partir de la deuxième publication.

## Tous les contrôleurs, ASIO et nouveau logo (terminés côté logiciel)
- Sept modèles courants reconnus d'office, assistant pour tous les autres, en MIDI comme en HID brut, import des réglages
  Mixxx, carte son du contrôleur en un clic. La page « Contrôleurs » remplace celles du Mk2 et du MIDI.
- ASIO sous Windows sans le kit de Steinberg, donc sans changer la licence : module `crates/audio-engine/src/asio`.
- Preuves : apprentissage joué contre des appareils simulés, assistant parcouru dans Chromium ; ASIO éprouvé contre un
  pilote d'essai (salle, casque, entrées, débranchement, réouverture), puis sous Wine à travers le vrai chemin de Windows :
  registre, COM et boucle de messages.
- Reste à faire sur de vrais appareils : voir `docs/VALIDATION_REPORT.md`.

## Mission du 30 décembre : phases A à I

### A. Clé de signature et minutes GitHub (terminée)
- La clé ne peut plus entrer dans le dépôt : `.gitignore`, règle gitleaks et contrôle avant chaque commit. Des scripts
  l'importent dans le trousseau ou dans GitHub sans jamais l'afficher, et vérifient qu'elle correspond à la clé publique.
- Une demande de fusion ne lance plus que l'essentiel, `scripts/verify-local` rejoue le reste sur place.

### B. Icônes (terminée)
- Fond transparent partout, liseré sombre fin, dessin propre aux petites tailles. `scripts/icons.mjs` régénère tout.
- Zone de notification : version claire ou sombre selon la barre des tâches.
- Preuve : `icons.test.ts` relit chaque fichier et chaque couche `.ico` et `.icns`, coins transparents, dessin ≥ 80 %.
  À confirmer à l'œil sur Windows et macOS.

### C. Inpulse 200 MK2, faders et guide de calage (terminée côté logiciel)
- **Faders gelés, cause trouvée** : la reprise comparait chaque geste à une copie en retard de l'état, l'octet de poids fort
  attendait l'octet fin, et le chemin passait par des verrous. Les contrôleurs écrivent maintenant directement dans des cases
  atomiques lues par le thread audio (`audio-engine/src/direct.rs`), et l'application ne fait que suivre.
- Reprise **Immédiat**, **Croisement** ou **Relatif**, sur 7 ou 14 bits ; filtre des appuis en double.
- Profil complet de l'Inpulse 200 MK2 : [docs/HARDWARE_INPULSE_200_MK2.md](docs/HARDWARE_INPULSE_200_MK2.md).
- Guide de calage pour les quatre decks et tous les contrôleurs, à l'écran et sur les flèches (`app-core/src/guide.rs`).
- Effets tenus au pad, huit par deck, chacun au choix. Moniteur MIDI et banc de test dans Diagnostic.
- Preuves : 17 000 messages d'affilée sans perte ni écart, butées exactes en trois sauts ou en 128 pas, 1 000 messages par
  seconde pendant la lecture avec l'interface limitée à 60 images par seconde, aucune allocation dans le thread audio, et un
  parcours complet dans Chromium. Jamais essayé sur le vrai contrôleur.

### D. Pads, Quantize et écran de démarrage (terminée côté logiciel)
- Lecture, CUE, Sync, boucles, sauts, pads et motifs partent **à l'appui**, pas au relâchement.
- **Quantize** unique dans la barre du haut, coupé d'origine, de 1/16 à 1 temps, pour les decks et le sampler. Sur un deck, un
  saut calé part tout de suite en gardant la phase ; un sample qui attend son cran clignote, et le bouton avec lui.
- **Repères prêts d'avance** : trois secondes après chaque repère sont décodées dès le chargement, avant le reste du morceau
  (`audio-engine/src/decode/cues.rs`). Tous les sons du sampler sont en mémoire au démarrage.
- Barre du haut : taille du buffer en millisecondes et latence mesurée du pad au son ; buffer 64, 128, 256 ou 512 en un menu.
- **Écran de démarrage réel** : la fenêtre s'ouvre d'abord, le cœur démarre derrière et annonce ses six étapes
  (`app-core/src/boot.rs`). « Démarrer sans attendre » au bout de cinq secondes, entrée d'office au bout de quinze. Une carte
  son bloquée ne retient plus l'application et ne fait perdre aucun réglage.
- Premier lancement dans la langue du système.
- Preuves : blocs préparés identiques à la lecture complète sur dix formats et deux fréquences ; parcours Chromium avec une
  carte son qui ne répond qu'au bout de neuf secondes. Latence réelle à mesurer sur une vraie carte.

### E. Formes d'onde (terminée côté logiciel)
- **Bandeau vide, cause trouvée** : le gain automatique, en décibels, servait de facteur. Un morceau fort donnait un nombre
  négatif, donc rien à l'écran. Chaque morceau est maintenant mis à l'échelle par ses propres niveaux, bande par bande, et une
  correction lente garde les passages calmes visibles (`normalize` dans `apps/desktop/src/lib/waveform.ts`).
- Graves en rouge, médiums en vert, aigus en bleu, partout : bandeau, vue d'ensemble, bibliothèque. La couleur du deck reste au
  choix dans Réglages, Apparence.
- Zoom en mesures visibles, de 2 à 32, commun à tous les decks et gardé : molette, boutons, touches `-` et `=`.
- Position `phrase.mesure.temps`, noms des phrases, premiers temps marqués, et **présence de la voix** : estimée au
  chargement, exacte dès que le stem de voix d'un modèle existe (`crates/analyzer/src/vocals.rs`).
- Grille corrigible sur le bandeau, avec un tempo tapé. Fin de morceau signalée autour de la vue d'ensemble.
- Le dessin suit un changement d'échelle de l'écran Windows sans redémarrage.
- Preuves : `apps/desktop/e2e/waves.spec.ts` compte les pixels de chaque couleur dans une capture de l'écran ; le même morceau
  18 dB plus bas donne le même dessin. À confirmer sur une vraie carte graphique et avec de vrais chanteurs.

### F. Stems (terminée côté logiciel)
- Aucun remplacement silencieux : sans modèle, l'application le dit et propose de le télécharger. L'étiquette nomme le modèle
  et la carte qui travaillent. Détail dans « Séparation de stems », plus haut, et mesures dans le rapport de validation.
- HTDemucs n'est pas proposé : ses poids ne sont pas libres. SCNet, SCNet-large, Mel-RoFormer et MDX-Net, sous licence MIT, le
  remplacent.

### G. Sources musicales (terminée côté logiciel)
- Un contrat commun, `MusicSourceProvider`, et six sources : Subsonic et Navidrome, Jellyfin, WebDAV, Spotify, Deezer,
  SoundCloud. Les morceaux d'un serveur personnel jouent pendant leur réception, avec toutes les fonctions.
- Spotify, Deezer et SoundCloud interdisent de mixer leurs morceaux : leurs playlists sont reliées aux fichiers locaux, le
  reste va dans la liste d'achats. La lecture SoundCloud prévue au cahier des charges demande un accord signé, voir
  [docs/SOURCES.md](docs/SOURCES.md).
- Échanges : export Traktor NML, crate Serato et CUE, import CUE et listes CSV, JSON, M3U8 ou texte.
- Preuves : `crates/app-core/tests/sources.rs`, `crates/library/tests/exchange.rs` et `apps/desktop/e2e/sources.spec.ts`,
  contre des serveurs locaux. Aucun vrai compte n'a été essayé.

### H. Écran « 2-Deck Pro » (terminée côté logiciel)
- Vue ouverte au départ : barre du haut, decks compacts, table à deux ou trois bandes, puis icônes, listes, morceaux et panneau
  de droite (`ProDeck.tsx`, `Browser.tsx`, `Side.tsx`). Les sept autres vues restent.
- Automix : durée en mesures, ordre, répétition, mixer maintenant, passer. Un titre illisible quitte la file au lieu de la
  bloquer.
- Paroles : `.lrc`, étiquettes du fichier, ou LRCLIB seulement à la demande. Sur la forme d'onde et en grand.
- Dossiers de l'ordinateur, morceaux mis de côté, fiche avec emplacement, doublons et stems, enchaînements déjà joués.
- **Manquaient au moteur, ajoutés** : frein vinyle, backspin et repères en boucle, aux pads, au clavier et sur tout
  contrôleur.
- **Trouvé et corrigé** : « En faire une playlist » échouait sur une soirée sans nom, et ces soirées s'affichaient sans titre.
- Preuves : `e2e/pro.spec.ts` et `e2e/browser.spec.ts` agissent sur le vrai moteur ; `every_automation_curve_reaches_the_sound`
  mesure chaque courbe de la Timeline ; l'essai à quatre decks vérifie aussi la découpe des enregistrements et la feuille CUE.

### I. Livraison (terminée côté logiciel)
- **Trouvé et corrigé** : avec un contrôleur branché, le bouton Réglages sortait de l'écran sous 1 600 pixels. La barre du haut
  se resserre maintenant par étapes, en mesurant ce qui dépasse.
- **Trouvé et corrigé** : deux failles de `zbus` et `zvariant`, publiées la veille, dans la version Linux.
- Mesures en direct en bas de tous les écrans, compteurs MIDI toujours actifs, diagnostic avec latences et trafic des
  contrôleurs.
- Déjà en place, revérifié : politique de sécurité stricte, neuf commandes exposées, chemins, archives, étiquettes et requêtes
  SQL piégés, dossiers surveillés, sauvegardes tournantes, nettoyage des caches, règle `udev`, minuteur `systemd`, journaux.
- `scripts/verify-local.sh` : 16 contrôles, tous verts. Application vérifiée pour Windows par compilation croisée.
- Version 0.2.0.
