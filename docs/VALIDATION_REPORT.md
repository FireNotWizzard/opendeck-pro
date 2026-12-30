# Rapport de validation

Version 0.2.0, 30 décembre 2026. Ce rapport sépare ce qui est prouvé par des tests automatiques de ce qui demande encore du
vrai matériel. Rien n'y est supposé.

## En bref

| | État |
|---|---|
| Moteur audio, analyse, bibliothèque, réseau | **Prouvé** par des tests automatiques sous Linux |
| Interface et application de bureau | **Prouvé** dans Chromium et dans la vraie fenêtre Tauri sous Linux |
| Sortie audio réelle | **Prouvé** à travers JACK, avec une carte factice ; jamais entendu sur une enceinte |
| Windows et macOS | **Prouvé pour la 0.1.0** par les mêmes tests automatiques sur Windows Server 2025 et macOS 15 (Apple Silicon), avec une sortie audio virtuelle ; refait à chaque publication, avant que les paquets soient proposés. Jamais essayé avec une vraie carte son. Les parcours complets de l'interface ne tournent que sous Linux |
| Contrôleurs | **Simulés** au niveau des octets USB et des messages MIDI ; aucun vrai appareil |
| ASIO sous Windows | **Simulé** avec un pilote d'essai, sous Linux et sous Wine ; aucun vrai pilote |
| Platines à timecode, carte graphique, vraies cartes multivoies | **Non essayé** |

## Ce qui est prouvé automatiquement

Machine de mesure : Linux, 4 cœurs, sans carte son ni carte graphique.

### Moteur temps réel
| Exigence | Résultat |
|---|---|
| Aucune allocation dans le rappel audio, C++ compris | 0 `malloc` ou `free` sur l'ensemble des fonctions (`realtime.rs`, qui vérifie aussi que la sonde les voit) |
| Quatre decks étirés, douze effets | 10 % d'un cœur en moyenne |
| Endurance de 25 minutes, mesurée sur la 0.1.0, à refaire sur la 0.2.0 : 4 decks, effets, enregistrement et analyse ensemble | 0 coupure, mémoire +0,4 Mo, charge 18 %, crête 65 %, alors que des compilations occupaient la machine |
| Boucles à l'échantillon près, sans clic | `loops_are_sample_accurate_and_click_free` |
| Synchro : tempo, temps et mesure en un appui, temps tenus après un saut | `smart_sync_locks_tempo_and_phase_and_holds`, `synced_deck_stays_in_phase_after_any_jump`, `sync_shows_and_fixes_a_bar_offset` |
| Le limiteur ne laisse rien dépasser | `never_exceeds_ceiling_even_on_brutal_input` |
| LUFS conforme aux signaux de référence EBU Tech 3341 | `ebu_tech_3341_reference_tones` |
| Tonalité verrouillée : hauteur juste et distorsion faible | `keylock_keeps_pitch_at_every_tempo`, `total_harmonic_distortion_is_low` |
| Frein, backspin et repères en boucle | `brake_and_backspin_stop_the_record_or_give_it_back_in_slip`, `a_cue_loop_starts_on_the_cue_and_stays_there` |
| Chaque courbe de la Timeline s'entend : volume, égaliseur, filtre, effet, cinq stems | `every_automation_curve_reaches_the_sound` |
| Commandes au hasard | 285 000 commandes de 110 sortes, aucun plantage, aucun son hors limites |

### Sortie audio
`device.rs` ouvre un vrai flux à quatre voies sur un serveur JACK. Un programme indépendant enregistre la sortie : la
musique est sur 1-2, le casque reste muet puis sonne quand on active la pré-écoute, et le micro entend ce qu'on lui
renvoie. Le serveur est ensuite tué puis relancé : la lecture continue, et le son revient seul.

### ASIO
- Un pilote d'essai, qui respecte l'interface binaire des vrais, joue le rôle de la carte à chaque passage des tests : salle
  et casque sur quatre voies, entrées et sorties ensemble, formats 16, 24, 32 bits et flottants, tailles de tampon
  imposées, réouverture demandée par le pilote, câble arraché puis rebranché sans perdre la lecture.
- La partie propre à Windows (registre, chargement par COM, boucle de messages, fenêtre de réglages) a été exécutée sous
  Wine 9 avec un pilote d'essai compilé en DLL, seule puis dans le programme Windows complet : quatre voies ouvertes à 48
  et 44,1 kHz, aucune coupure, le tout rendu à la fermeture.
- **Aucun pilote de fabricant n'a été essayé** : ils ont chacun leurs habitudes.

### Contrôleurs
- **Inpulse 200 MK2 simulé, dans l'application complète** (`app-core/tests/inpulse.rs`) : plus de 1 000 messages par seconde
  pendant deux secondes sur les faders, le tempo et les plateaux, aucun perdu, chaque fader suivi pendant la rafale, butées
  exactes ; trois modes de reprise ; flèches, voyants, boucles, pads d'effet et volumes MASTER et casque laissés au matériel.
- **Rafales** (`hardware/tests/burst.rs`) : 17 000 messages d'affilée sur toutes les commandes, dans les trois modes, sans un
  cran de plateau perdu ; course entière en trois sauts ou en 128 pas depuis cinq positions de départ.
- L'apprentissage retrouve boutons, potentiomètres, encodeurs et jogs, en MIDI (7 et 14 bits) comme dans des octets USB
  bruts, malgré les valeurs qui tremblent.
- L'assistant est parcouru en entier dans Chromium, contre le vrai moteur et un contrôleur virtuel.
- Les sept réglages fournis suivent les listes de messages des fabricants, relues une à une, jamais les appareils.

### Analyse, stems et bibliothèque
- Tempo, grille, tonalité (les 24) et structure retrouvés sur des morceaux de synthèse dont la réponse est connue. **La
  précision sur de la vraie musique n'est pas chiffrée** : aucun corpus libre annoté n'a été utilisé.
- Stems : les cinq modèles du catalogue ont été téléchargés, leurs empreintes vérifiées, puis exécutés sur un processeur
  virtuel à 4 cœurs, sur 24 secondes de musique de synthèse dont chaque partie est connue.

  | Modèle | Vitesse, 4 cœurs | Somme des stems, écart au morceau | Batterie / basse retrouvées |
  |---|---|---|---|
  | SCNet-large (INT8) | 0,5 × la lecture | −75 dB | 30 / 38 dB |
  | SCNet (INT8) | 2,0 × | −75 dB | 27 / 36 dB |
  | Mel-RoFormer (FP16) | 0,3 × | −78 dB | voix et instrumental seuls |
  | MDX-Net voix | 3,1 × | −78 dB | voix et instrumental seuls |
  | MDX-Net 4 stems | 0,8 × | −75 dB | 21 / 24 dB |

  Sur ces extraits, aucun décalage, aucune valeur invalide, aucune saturation ajoutée. La voix de synthèse n'a rien d'une
  vraie voix : elle est retrouvée à 7 dB par MDX-Net, 6 dB par Mel-RoFormer et 2 dB par les SCNet, ce qui ne dit rien de
  la qualité sur un chanteur. **Aucune mesure n'a été faite sur de la vraie musique, ni sur une carte graphique.**
- Le parcours complet est joué avec MDX-Net et SCNet-large : téléchargement, empreinte, essai de vitesse, séparation sur un
  deck, relecture depuis le cache. Sans modèle, un test vérifie que rien n'est séparé et que l'écran le dit.
- Imports et exports rekordbox, Traktor, Serato et M3U relus après écriture, à partir de fichiers construits d'après les
  formats documentés, pas de collections réelles.
- Imports VirtualDJ, Mixxx et Engine DJ lus dans des bases fabriquées d'après leurs structures publiées. **Aucune
  installation réelle de ces logiciels n'a été essayée** : une version récente peut avoir changé.
- Sources musicales : Subsonic, Jellyfin, WebDAV, Spotify, Deezer et SoundCloud sont essayés de bout en bout contre des
  serveurs locaux écrits pour le test, jamais contre les vrais services ni avec un vrai compte. Sont vérifiés : un morceau
  qui joue avant d'être entièrement reçu, une coupure reprise sans redemander d'octet, une copie identique à l'original,
  la connexion en trois étapes, le renouvellement des jetons à usage unique et l'attente imposée par un service saturé.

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
- 86 tests unitaires et 41 parcours complets dans Chromium, contre le vrai moteur.
- L'écran « 2-Deck Pro » est parcouru en entier, à sept largeurs de 1 100 à 1 920 pixels, avec un contrôleur branché et un
  enregistrement en cours : rien ne dépasse. Automix, Sidelist, Proches, Infos, Paroles, historique et dossiers sont essayés
  sur la vraie bibliothèque.
- Les paroles LRCLIB sont essayées contre un serveur local écrit pour le test, jamais contre le vrai service.
- La télécommande est pilotée par un second navigateur à la taille d'un téléphone, jamais par un vrai téléphone.
- Dans la vraie fenêtre Tauri, sous WebKitGTK : ouverture, lecture, visuels, second lancement, confirmation avant de
  fermer pendant un set, politique de sécurité effective.
- La fluidité à 60 images par seconde n'a pas pu être mesurée : la machine de mesure dessine sans carte graphique.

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
  le `.deb` passent d'une version à la suivante d'un clic et se relancent, réglages gardés. Si un morceau joue, il continue et
  l'installation attend. Un octet modifié ou une ancienne version déguisée en nouvelle sont refusés. Aucune requête ne part
  avant l'accord. La fenêtre de mot de passe du `.deb` (`pkexec`) n'a pas été vue, l'essai tournant en administrateur.
  Sous **Windows**, `scripts/try-update.mjs` doit refaire ce parcours après chaque publication, à partir de la deuxième :
  il n'a pas encore tourné. Sous **macOS**, seules la fabrication et la signature sont vérifiées, jamais le remplacement de
  l'application.
- Reproductibilité : deux fabrications dans deux dossiers différents donnent `opendeck-pro` et `opendeck-cli` identiques à
  l'octet près. Le `.deb` qui les contient diffère par ses dates.

## Ce qui demande du vrai matériel

### Votre contrôleur
- **Inpulse 200 MK2** : numéros des boutons et des voyants, sens du fader de tempo, couleurs de l'anneau, réaction sous des
  gestes très rapides. Marche à suivre dans [HARDWARE_INPULSE_200_MK2.md](HARDWARE_INPULSE_200_MK2.md).
Peuvent différer de la simulation : le nom du port MIDI, l'effet des voyants, le nombre de crans par tour de jog, le
comportement du pilote Windows.

**À faire, deux minutes** : Réglages, **Contrôleurs**, essayez chaque commande. Celle qui ne répond pas se corrige avec
**Personnaliser** ou **Compléter**, sans toucher au code. `opendeck-cli controller monitor` montre ce que l'appareil envoie.
Le DJ Console Mk2 a en plus un test guidé, avec un rapport à copier : [son guide](controllers/hercules-dj-console-mk2.md).

### Le reste
| À vérifier | Comment | Attendu |
|---|---|---|
| Salle et casque sur la carte du contrôleur | Réglages, Contrôleurs, **Utiliser cette carte son** | Pré-écoute au casque seul |
| Pilote ASIO de votre carte | Réglages, Audio : la sortie marquée ASIO, puis **Réglages du pilote** | Le son sort, la fenêtre s'ouvre, changer le tampon rouvre la carte |
| Latence sur votre carte | Vue Diagnostic, tampon de 256 puis 128 | « Coupures » stable pendant dix minutes |
| Deux cartes à la fois | Casque sur une autre carte | Pas de décalage au bout de 30 minutes |
| Latence du pad au son | Barre du haut, buffer sur 128 ou 64, taper un repère | Moins de 10 ms affichées, sans coupure |
| Débranchement USB | Retirer la carte pendant la lecture | La lecture continue, le son revient en rebranchant |
| Platines à timecode | Réglages, Vinyle timecode, Vérifier le signal | 1,00× à 33 tours |
| Modèles de stems sur de vrais morceaux | Vue Stems, télécharger, séparer, puis **A Original / B Somme** | Voix et instruments nets, aucune différence de niveau entre A et B |
| CUDA, DirectML, CoreML | Installer un modèle, lire l'étiquette et la vitesse annoncée | L'accélérateur est nommé et plus rapide que le processeur, sinon « CPU » s'affiche |
| Navidrome, Jellyfin, Nextcloud ou NAS | Toutes les sources, **Relier**, puis charger un morceau | Il joue avant la fin de la réception |
| Compte Spotify Premium | [L'assistant en trois étapes](SOURCES.md) | « Connecté en tant que… », puis vos playlists |
| Lumières Art-Net | Un boîtier sur le réseau local | Couleurs calées sur le tempo |
| Windows, macOS | Installer le paquet, jouer dix minutes | |

## Refaire ces mesures
```bash
just check && just test && just e2e && just audit
just jack              # vraie sortie audio, demande jackd2
just fuzz 600
just endurance 1500
```
