# Guide d'utilisation

[Écran](#lécran) · [Musique](#votre-musique) · [Mixer](#mixer) · [Stems](#stems) · [Effets](#effets) ·
[Sampler](#sampler-et-motifs) · [Automix](#automix-et-suggestions) · [Enregistrer](#enregistrer-et-diffuser) ·
[Timeline](#timeline) · [Visuels](#visuels-vidéo-karaoké-et-lumières) · [Contrôleurs](#contrôleurs-et-platines) ·
[Raccourcis](#raccourcis) · [Dépannage](#dépannage)

## L'écran
En haut, sept vues : **2 decks**, **4 decks**, **Pads**, **Stems**, **Préparation**, **Timeline** et **Diagnostic**.
En bas, les panneaux Bibliothèque, Effets, Sampler, Motifs, Assistant et Micro.

`Ctrl K` ouvre la **palette de commandes** : tapez ce que vous cherchez, « boucle deck 2 » ou « mode jour », puis Entrée.
Survolez un bouton pour savoir à quoi il sert. `F8` passe en mode jour, lisible en plein soleil.

## Votre musique

### Ajouter
**Outils, Ajouter un dossier**, ou glissez des fichiers dans la fenêtre. MP3, FLAC, WAV, AIFF, AAC, ALAC, Ogg et Opus
sont lus directement ; les autres formats passent par FFmpeg s'il est installé. Les fichiers restent où ils sont.

L'analyse mesure tempo, grille rythmique, tonalité, énergie, volume perçu et phrases. Vous pouvez mixer pendant ce
temps, elle ralentit d'elle-même. Dans **Réglages, Bibliothèque**, un **dossier surveillé** ajoute tout ce que vous y
déposez.

### Venir d'un autre logiciel
**Outils, Importer rekordbox, Traktor, Serato, M3U**. Repères, boucles, grilles et playlists sont repris selon ce que
contient le fichier, et votre logiciel actuel n'est jamais modifié.

| Depuis | Fichier |
|---|---|
| rekordbox | Fichier, Exporter la collection au format xml |
| Traktor | `collection.nml`, dans Documents, Native Instruments |
| Serato | dossier `_Serato_`, dans Musique |
| Autre | playlist `.m3u` ou `.m3u8` |

### Classer et trouver
- La recherche porte sur le titre, l'artiste, l'album et les étiquettes. Le bouton **Compatible** ne garde que ce qui
  s'enchaîne avec le deck qui joue.
- Une **playlist intelligente** se remplit seule selon vos règles : « note d'au moins 4 et pas joué depuis 60 jours ».
- **Chercher les doublons** reconnaît un même enregistrement en MP3 et en FLAC. Fusionner garde un morceau avec tous les
  repères, sans effacer de fichier.
- **Ranger les fichiers** les déplace selon vos tags. Vous voyez l'aperçu avant, et chaque rangement s'annule.
- **Exporter vers une clé USB** copie les morceaux avec des playlists M3U8 et un fichier rekordbox XML.

### Corriger une grille
Sur le deck, **Plus d'outils, Corriger la grille rythmique** : décalez, doublez ou divisez le tempo, tapez-le, ou placez
le premier temps. Pour un batteur humain, activez **Grille souple** dans Réglages, Analyse, puis réanalysez.

## Mixer

### Les decks
- **CUE** se tient : le morceau joue depuis le repère tant que vous appuyez.
- **Sync** cale tempo, phase et mesure. Clic droit pour ne caler que le tempo.
- **Q** (quantification) fait tomber boucles et repères sur le temps.
- **Slip** : la lecture continue en silence pendant un scratch ou une boucle, et reprend là où elle en serait.
- **Verrouiller la tonalité** garde la hauteur quand le tempo change. Transposez de 12 demi-tons au plus.
- Faites tourner le plateau pour scratcher. Glissez la forme d'onde pour vous déplacer.

### Les pads
Huit pads par deck. Leur mode se choisit au-dessus : repères, boucles
enregistrées, boucle automatique, roll, slicer, sauts, hauteur et sampler.
Clic sur un pad vide : le repère est posé. Clic droit : nom, couleur, suppression.

### La table
Trois bandes d'égaliseur, un bouton d'effet rapide (filtre, écho, souffle…) et le volume par voie. Le crossfader va du
fondu doux à la coupe franche pour le scratch. Double-clic sur un bouton : retour à zéro.

Le **limiteur** empêche la saturation. Restez vers −9 LUFS sur l'indicateur : au-delà, il écrase le son.

### Casque
Il faut une carte à quatre voies, ou deux cartes. Dans **Réglages, Audio** : Master sur 1-2 et Casque sur 3-4, ou
**Casque sur une autre carte**. Appuyez sur le bouton casque du deck à écouter. **Split** met la pré-écoute à gauche et
la salle à droite.

Pour une table de mixage externe, affectez chaque paire de sorties à un deck.

## Stems
![Vue Stems](images/stems.jpg)

Vue **Stems**, bouton **Séparer**. Coupez, baissez ou envoyez en effet chaque partie. **Acapella** et **Instrumental**
sont à un clic. Le calcul commence autour de la tête de lecture : vous pouvez jouer pendant qu'il avance, et le résultat
est gardé pour la prochaine fois.

| Modèle | Téléchargement | Pour |
|---|---|---|
| **Lite** | aucun | Essayer, dépanner. Approximatif, surtout sur un morceau mono |
| **MDX-Net** | 30 Mo (voix) ou 119 Mo | Un bon compromis sur processeur |
| **HTDemucs** | 136 à 316 Mo | La meilleure qualité. Carte graphique conseillée en direct |

Avant une soirée, préparez vos morceaux à l'avance : `opendeck-cli stems --crate-name "Samedi"`.

## Effets
Panneau **Effets** : trois emplacements par chaîne, une chaîne par deck, plus master, micro, sampler et stems. La durée se
règle en temps. Enregistrez un réglage en préréglage, ou toute la chaîne.

## Sampler et motifs
Quatre banques de seize pads. Clic droit pour charger un son, ou glissez un morceau dessus. Trois modes : **coup**,
**tenu** et **boucle**, cette dernière suivant le tempo général. Le panneau **Motifs** est une boîte à rythmes à huit
pistes calée sur le mix.

## Automix et suggestions
Le panneau **Assistant** propose la suite d'après la tonalité, le tempo, l'énergie, le genre et l'humeur. Vous réglez
l'importance de chaque critère. Glissez des morceaux dans la file, choisissez la transition, puis `F10`. Avec **Sans
fin**, l'assistant complète la file. Reprenez la main quand vous voulez.

## Enregistrer et diffuser
`F9` enregistre le mix. À l'arrêt, vous trouvez l'audio, une feuille CUE et la liste des morceaux dans
`Musique/OpenDeck/Enregistrements`. Clic droit sur le bouton pour le format (WAV, FLAC, Ogg, MP3 avec FFmpeg) et le
découpage par morceau.

Pour une webradio : **Réglages, Enregistrer, diffuser**, renseignez le serveur, puis **Démarrer la diffusion**. En cas de
coupure réseau, l'application se reconnecte seule.

Enregistrer ou diffuser de la musique protégée demande les droits correspondants.

## Timeline
![Vue Timeline](images/timeline.jpg)

Glissez des morceaux, ou sélectionnez-les puis **Monter la sélection** : tempo, calage et transitions sont posés pour
vous. Déplacez les clips, rognez les bords, `S` pour couper, et dessinez des courbes de volume, d'égaliseur, de filtre
ou de stems. **Exporter** calcule le mix sans l'écouter.

## Visuels, vidéo, karaoké et lumières
La **fenêtre des visuels** se glisse sur un second écran : `F` pour le plein écran, `1` à `4` pour la scène. Un clip vidéo
chargé sur un deck suit le tempo (FFmpeg nécessaire). Pour le karaoké, placez le `.cdg` à côté du `.mp3` avec le même nom.
**Réglages, Lumières** envoie des couleurs calées sur le tempo en Art-Net.

## Contrôleurs et platines
- **Contrôleur** : branchez-le, puis Réglages, **Contrôleurs**. Un modèle connu est prêt tout de suite. Pour tout autre,
  **Configurer** ouvre un assistant qui vous fait bouger chaque commande une fois, même si l'appareil ne parle pas MIDI.
  La carte son qu'il contient se choisit au même endroit. Détails dans le [guide des contrôleurs](CONTROLLERS.md).
- **Vinyle timecode** : branchez les platines sur les entrées de la carte son, affectez-les dans Audio, puis Réglages,
  Vinyle timecode, **Vérifier le signal**. À 33 tours, la vitesse doit afficher 1,00×.

## Envoyer depuis un téléphone, sauvegarder en ligne
**Réglages, Cloud et Wi-Fi**. Le **portail** affiche un code QR : le téléphone, sur le même réseau, envoie ses fichiers.
L'adresse expire. La **synchronisation** chiffre la bibliothèque avant de l'envoyer vers un dossier, un serveur WebDAV
ou S3. Notez la phrase secrète : sans elle, rien n'est récupérable.

## Raccourcis
Les touches correspondent à un clavier AZERTY. Tout se change dans **Réglages, Raccourcis**. Le mode **Laptop** affiche
la touche sur chaque bouton.

| Action | Deck 1 | Deck 2 |
|---|---|---|
| CUE (tenir) | `A` | `U` |
| Lecture, pause | `Z` | `I` |
| Sync | `E` | `O` |
| Boucle | `R` | `P` |
| Casque | `T` | `Y` |
| Ralentir, accélérer (tenir) | `Q`, `S` | `J`, `K` |
| Saut arrière, avant | `D`, `F` | `L`, `M` |
| Boucle moitié, double | `W`, `X` | `B`, `N` |
| Censure (tenir) | `C` | `,` |
| Hot cues 1 à 4 (`Maj` : 5 à 8) | `1` à `4` | `7` à `0` |
| Charger la sélection | `Maj ←` | `Maj →` |

| Général | |
|---|---|
| `G`, `V`, `H` | Crossfader à gauche, au centre, à droite |
| `↑`, `↓`, `Entrée` | Choisir un morceau, le charger sur un deck libre |
| `Espace` | Pré-écouter au casque |
| `Ctrl F` | Rechercher |
| `Ctrl O`, `Ctrl Maj O` | Ajouter des fichiers, un dossier |
| `F8`, `F9`, `F10`, `F11` | Mode jour, enregistrer, Automix, plein écran |
| `Ctrl K`, `Ctrl ,` | Palette, réglages |

## Dépannage
| Problème | Essayez |
|---|---|
| Pas de son | Réglages, Audio : la bonne sortie est-elle choisie ? « Sortie virtuelle » veut dire qu'aucune carte n'a pu s'ouvrir |
| Craquements | Montez le tampon d'un cran. Vue Diagnostic : « Coupures » doit rester stable |
| Réaction lente | Baissez le tampon. Sous Windows, choisissez la sortie ASIO de votre carte. Sous Linux, une sortie JACK si PipeWire ou JACK est présent |
| La carte ASIO ne s'ouvre pas | Est-elle branchée ? Fermez les autres logiciels de musique, puis essayez **Réglages du pilote** dans Réglages, Audio |
| Pas de casque | La carte a-t-elle quatre voies ? Sinon, choisissez une deuxième carte |
| Tempo doublé ou divisé par deux | Boutons ×2 et ÷2 de la grille, ou bornes de tempo dans Réglages, Analyse |
| « Fichier introuvable » | Outils, Retrouver les fichiers déplacés : la recherche se fait sur le contenu |
| MP3 grisé, pas de vidéo | Installez FFmpeg puis relancez |
| Contrôleur muet | [Guide des contrôleurs](CONTROLLERS.md#mon-contrôleur-napparaît-pas) |
| Fenêtre blanche ou saccadée sous Linux | [Exploitation, WebKit](OPERATIONS.md#fenêtre-blanche-ou-lente-sous-linux) |

Pour demander de l'aide : vue Diagnostic, **Exporter le diagnostic**. Le fichier ne contient ni chemin, ni titre, ni
donnée personnelle.
