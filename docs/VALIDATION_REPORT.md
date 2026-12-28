# Rapport de validation

Version 0.1.0, 27 décembre 2026, complété le 28 pour la 0.2.0. Ce rapport sépare ce qui est prouvé par des tests automatiques de ce qui demande encore
du vrai matériel. Rien n'y est supposé.

## En bref

| | État |
|---|---|
| Moteur audio, analyse, bibliothèque, réseau | **Prouvé** par des tests automatiques sous Linux |
| Interface et application de bureau | **Prouvé** dans Chromium et dans la vraie fenêtre Tauri sous Linux |
| Sortie audio réelle | **Prouvé** à travers JACK, avec une carte factice ; jamais entendu sur une enceinte |
| Windows et macOS | **Prouvé** par les mêmes tests automatiques sur Windows Server 2025 et macOS 15 (Apple Silicon), avec une sortie audio virtuelle ; jamais essayé avec une vraie carte son. Les nouveautés de la 0.2.0 (interface, Jam, nouveaux imports, serveur, télécommande) n'ont tourné que sous Linux |
| Hercules DJ Console Mk2 | **Simulé** au niveau des octets USB et MIDI ; aucun vrai boîtier |
| Platines à timecode, ASIO, carte graphique, vraies cartes multivoies | **Non essayé** |

## Ce qui est prouvé automatiquement

Machine de mesure : conteneur Linux, 4 cœurs, sans carte son ni carte graphique.

### Moteur temps réel
| Exigence | Résultat |
|---|---|
| Aucune allocation dans le rappel audio, C++ compris | 0 `malloc` ou `free` sur l'ensemble des fonctions (`realtime.rs`, qui vérifie aussi que la sonde les voit) |
| Quatre decks étirés, douze effets | 10 % d'un cœur en moyenne |
| Endurance de 25 minutes : 4 decks, effets, enregistrement et analyse ensemble | 0 coupure, mémoire +0,4 Mo, charge 18 %, crête 65 %, alors que des compilations occupaient la machine |
| Boucles à l'échantillon près, sans clic | `loops_are_sample_accurate_and_click_free` |
| Synchro : tempo, temps et mesure en un appui, temps tenus après un saut | `smart_sync_locks_tempo_and_phase_and_holds`, `synced_deck_stays_in_phase_after_any_jump`, `sync_shows_and_fixes_a_bar_offset` |
| Le limiteur ne laisse rien dépasser | `never_exceeds_ceiling_even_on_brutal_input` |
| LUFS conforme aux signaux de référence EBU Tech 3341 | `ebu_tech_3341_reference_tones` |
| Tonalité verrouillée : hauteur juste et distorsion faible | `keylock_keeps_pitch_at_every_tempo`, `total_harmonic_distortion_is_low` |
| Commandes au hasard | 285 000 commandes de 110 sortes, aucun plantage, aucun son hors limites |

### Sortie audio
`device.rs` ouvre un vrai flux à quatre voies sur un serveur JACK. Un programme indépendant enregistre la sortie : la
musique est sur 1-2, le casque reste muet puis sonne quand on active la pré-écoute, et le micro entend ce qu'on lui
renvoie. Le serveur est ensuite tué puis relancé : la lecture continue, et le son revient seul.

### Analyse, stems et bibliothèque
- Tempo, grille, tonalité (les 24) et structure retrouvés sur des morceaux de synthèse dont la réponse est connue. **La
  précision sur de la vraie musique n'est pas chiffrée** : aucun corpus libre annoté n'a été utilisé.
- Stems : séparateur léger mesuré ; chaîne ONNX vérifiée avec de petits modèles fabriqués pour le test. **Les modèles
  MDX-Net et HTDemucs n'ont jamais été téléchargés ni exécutés ici**, le réseau du conteneur l'interdisant. Leurs
  empreintes SHA-256 viennent des pages de leurs auteurs : si l'une est fausse, l'installation est refusée.
- Imports et exports rekordbox, Traktor, Serato et M3U relus après écriture, à partir de fichiers construits d'après les
  formats documentés, pas de collections réelles.
- Imports VirtualDJ, Mixxx et Engine DJ lus dans des bases fabriquées d'après leurs structures publiées. **Aucune
  installation réelle de ces logiciels n'a été essayée** : une version récente peut avoir changé.
- Serveur personnel : l'API Subsonic et celle de Jellyfin sont essayées contre des serveurs locaux écrits pour le test, pas
  contre un vrai Navidrome ou Jellyfin.

### Sécurité
- 86 450 fichiers audio et 489 676 listes déformés. Deux défauts trouvés et corrigés : une panique du lecteur WAV de
  Symphonia, et des échantillons non finis transmis au moteur.
- Tous les tests repassés sous AddressSanitizer, code C et C++ des dépendances compris : aucune erreur dans OpenDeck Pro.
  Une lecture d'un élément après une table constante dans l'encodeur Vorbis tiers, sans effet sur le résultat.
- Injection SQL, traversée de chemins, tags contenant du HTML, SVG, noms réservés Windows : refusés ou neutralisés.
- Portail, WebDAV, S3, Icecast et Shoutcast testés contre de vrais serveurs locaux écrits pour l'occasion, pas contre des
  services du commerce.
- `cargo audit`, `cargo deny`, `pnpm audit` et `gitleaks` sans alerte. Restent des avis « non maintenu » sur des
  dépendances indirectes de Tauri et de `keyring`.

### Interface
- 47 tests unitaires et 25 parcours complets dans Chromium, contre le vrai moteur.
- La télécommande est pilotée par un second navigateur à la taille d'un téléphone, jamais par un vrai téléphone.
- Dans la vraie fenêtre Tauri, sous WebKitGTK : ouverture, lecture, visuels, second lancement, confirmation avant de
  fermer pendant un set, politique de sécurité effective.
- La fluidité à 60 images par seconde n'a pas pu être mesurée : le conteneur dessine sans carte graphique.

### Paquets
- **Linux** : le `.deb` a été installé, puis l'application et `opendeck-cli` lancés depuis le paquet. L'AppImage a été
  extraite et lancée. Dans les deux cas : fenêtre ouverte, moteur actif, politique de sécurité en place, puis
  désinstallation propre. Essai dans un écran virtuel, sous Ubuntu 22.04 et 24.04, pas sur un vrai bureau.
- **Windows et macOS** : les deux `.msi`, le `.exe` et le `.dmg` Apple Silicon ont été installés puis lancés sur Windows
  Server 2025 et macOS 15. La fenêtre a été vérifiée à l'image pour un `.msi`, le `.exe` et le `.dmg`. Le `.dmg` Intel est
  essayé sur Apple Silicon, à travers Rosetta, jamais sur un Mac Intel. Ce sont des machines virtuelles sans carte son, et
  les avertissements de SmartScreen et de Gatekeeper n'ont pas été rencontrés, car les paquets n'y sont pas téléchargés
  par un navigateur.
- **Après une panne** : chaque paquet est arrêté brutalement puis relancé aussitôt, et l'application se rouvre. Sous
  Windows, elle s'ouvre aussi quand WebView2 est resté figé, grâce à un dossier de secours.
- **Mise à jour depuis l'application** : essayée sous Linux avec de vrais paquets signés, dans un écran virtuel. L'AppImage et
  le `.deb` passent de 0.2.0 à 0.2.1 d'un clic et se relancent, réglages gardés. Si un morceau joue, il continue et
  l'installation attend. Un octet modifié ou une ancienne version déguisée en nouvelle sont refusés. Aucune requête ne part
  avant l'accord. La fenêtre de mot de passe du `.deb` (`pkexec`) n'a pas été vue, l'essai tournant en administrateur.
  Sous **Windows**, `scripts/try-update.mjs` doit refaire ce parcours après chaque publication, à partir de la deuxième :
  il n'a pas encore tourné. Sous **macOS**, seules la fabrication et la signature sont vérifiées, jamais le remplacement de
  l'application.
- Reproductibilité : deux fabrications dans deux dossiers différents donnent `opendeck-pro` et `opendeck-cli` identiques à
  l'octet près. Le `.deb` qui les contient diffère par ses dates.

## Ce qui demande du vrai matériel

### Hercules DJ Console Mk2
Les 47 commandes et les voyants passent par un simulateur, en HID et en MIDI, jusqu'au moteur. Le format des messages
vient de sources publiques. Peuvent donc différer sur votre boîtier : l'ordre exact des octets, l'effet des voyants, le
nombre de crans par tour, le nom du port MIDI, le comportement du pilote Windows.

**À faire, deux minutes** : vue Diagnostic, **Tester et calibrer le Mk2**, puis **Copier le rapport**. Si une commande ne
répond pas, `opendeck-cli mk2 monitor` montre les octets reçus : il suffit de corriger
`crates/hardware/profiles/hercules-mk2.json`, sans toucher au code.

### Le reste
| À vérifier | Comment | Attendu |
|---|---|---|
| Salle et casque sur la carte du Mk2 | Réglages, Audio : sorties 1-2 et 3-4 | Pré-écoute au casque seul |
| Latence sur votre carte | Vue Diagnostic, tampon de 256 puis 128 | « Coupures » stable pendant dix minutes |
| Deux cartes à la fois | Casque sur une autre carte | Pas de décalage au bout de 30 minutes |
| Débranchement USB | Retirer la carte pendant la lecture | La lecture continue, le son revient en rebranchant |
| Platines à timecode | Réglages, Vinyle timecode, Vérifier le signal | 1,00× à 33 tours |
| MDX-Net et HTDemucs | Les installer, séparer un morceau | Voix et instruments nets |
| CUDA, DirectML, CoreML | Choisir le moteur de calcul | Plus rapide que le processeur, sinon repli |
| Lumières Art-Net | Un boîtier sur le réseau local | Couleurs calées sur le tempo |
| Windows, macOS | Installer le paquet, jouer dix minutes | |

## Refaire ces mesures
```bash
just check && just test && just e2e && just audit
just jack              # vraie sortie audio, demande jackd2
just fuzz 600
just endurance 1500
```
