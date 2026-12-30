# Guide d'utilisation

[Écran](#lécran) · [Musique](#votre-musique) · [Mixer](#mixer) · [Stems](#stems) · [Effets](#effets) ·
[Sampler, motifs, Jam](#sampler-motifs-et-jam) · [Automix](#automix-et-suggestions) ·
[Enregistrer](#enregistrer-et-diffuser) · [Timeline](#timeline) · [Téléphone](#le-téléphone) ·
[Visuels](#visuels-vidéo-karaoké-et-lumières) · [Contrôleurs](#contrôleurs-et-platines) ·
[Raccourcis](#raccourcis) · [Dépannage](#dépannage)

## L'écran
En haut à gauche, le menu des vues : **2-Deck Pro**, ouverte au départ, **2-Deck**, **4-Deck**, **Pads**, **Stems**,
**Préparation**, **Timeline** et **Diagnostic**, de `Ctrl 1` à `Ctrl 8`. À côté, **FX** et **…** ouvrent les effets, le sampler,
les motifs, le Jam, l'assistant et le micro. `²` donne toute la place à la liste : les decks restent en haut, sur une ligne
chacun.

Au centre de la barre du haut, le **tempo général**, le **métronome** (au casque, ou dans la salle par clic droit) et
**Caler tous les decks**. À droite, le micro, l'enregistrement, la diffusion, le niveau **MASTER**, la durée du set (un clic
montre l'heure) et un voyant : vert, le son va bien.

### La vue 2-Deck Pro
De haut en bas : les formes d'onde, les deux decks autour de la table, puis votre musique en quatre parties.
- **Les icônes, à gauche** : toute la musique, albums, playlists, historique, nouvelle playlist, **dossiers de
  l'ordinateur**, musique en ligne, liste d'achats et réglages. Un service pâle reste à connecter.
- **La colonne** : vos **Listes**, ou l'**Historique** de vos soirées, à exporter ou à transformer en playlist. La baguette
  range les fichiers, la flèche relit les dossiers surveillés. Un second clic sur l'icône des playlists ferme la colonne.
- **La liste** : un point vert dit que le morceau est analysé, un point vide qu'il ne l'est pas encore, un point rouge que le
  fichier a disparu.
- **Le panneau de droite** : **Automix**, **Sidelist** (morceaux mis de côté, gardés d'une soirée à l'autre), **Proches**
  (ce qui s'enchaîne avec le deck qui joue), **Infos** (fiche, emplacement, doublons, stems) et **Paroles**.

Sur chaque deck, un clic sur la tonalité transpose de 12 demi-tons au plus. Le cadran se tourne à la souris comme un
plateau, et son anneau montre l'écart de temps avec l'autre deck. **EQ 3**, au centre de la table, passe à deux bandes et un
filtre, comme sur l'Inpulse 200 MK2.

`Ctrl K` ouvre la **palette de commandes** : tapez ce que vous cherchez, « boucle deck 2 » ou « mode jour », puis Entrée.
Survolez un bouton pour savoir à quoi il sert. `F8` passe en mode jour, lisible en plein soleil. Couleurs des decks,
platine, lignes serrées et formes d'onde verticales : **Réglages, Apparence**.

## Votre musique

### Ajouter
**Outils, Ajouter un dossier**, ou glissez des fichiers dans la fenêtre. MP3, FLAC, WAV, AIFF, AAC, ALAC, Ogg et Opus
sont lus directement ; les autres formats passent par FFmpeg s'il est installé. Les fichiers restent où ils sont.

L'analyse mesure tempo, grille rythmique, tonalité, énergie, volume perçu et phrases. Vous pouvez mixer pendant ce
temps, elle ralentit d'elle-même. Dans **Réglages, Bibliothèque**, un **dossier surveillé** ajoute tout ce que vous y
déposez.

Les **dossiers de l'ordinateur** se parcourent aussi sans rien ajouter : le bouton **1** ou **2** d'un fichier le charge sur ce
deck et le met dans la bibliothèque.

### Venir d'un autre logiciel
**Outils, Reprendre un autre logiciel DJ**. Les collections trouvées sur l'ordinateur et sur les clés USB sont proposées en
haut : un clic suffit. Repères, boucles, grilles et playlists sont repris selon ce que contient le fichier, et votre
logiciel actuel n'est jamais modifié.

| Depuis | Fichier |
|---|---|
| rekordbox | Fichier, Exporter la collection au format xml |
| Traktor | `collection.nml`, dans Documents, Native Instruments |
| Serato | dossier `_Serato_`, dans Musique |
| VirtualDJ | `database.xml`, dans le dossier VirtualDJ |
| Mixxx | `mixxxdb.sqlite`, dans le dossier de réglages de Mixxx |
| Engine DJ | `m.db`, dans Engine Library, Database2 |
| Autre | playlist `.m3u` ou `.m3u8`, feuille `.cue` d'un mix ou d'un album |

Dans l'autre sens, **Exporter** sur une playlist écrit un fichier rekordbox XML, Traktor NML, M3U8, CUE ou texte, ou une
crate Serato.

### Classer et trouver
- La recherche porte sur le titre, l'artiste, l'album et les étiquettes. Ajoutez des critères : `bpm:120-126`,
  `clé:~8A` (tout ce qui va avec 8A), `énergie:>6`, `année:2015-2020`, `#ouverture`, `-remix`. Le bouton **?** les liste.
- Le bouton **Compatible** ne garde que ce qui s'enchaîne avec le deck qui joue.
- **Albums** montre les pochettes. Clic droit sur les titres de colonnes pour choisir ce qui s'affiche.
- **Santé de la bibliothèque** (le cœur) compte les fichiers perdus, sans genre ou de mauvaise qualité, et propose de
  corriger lettres abîmées, publicités et numéros dans les titres. Vos fichiers ne sont pas touchés, et tout s'annule.
- Une **playlist intelligente** se remplit seule selon vos règles : « note d'au moins 4 et pas joué depuis 60 jours ».
- **Chercher les doublons** reconnaît un même enregistrement en MP3 et en FLAC. Fusionner garde un morceau avec tous les
  repères, sans effacer de fichier.
- **Ranger les fichiers** les déplace selon vos tags. Vous voyez l'aperçu avant, et chaque rangement s'annule.
- **Exporter vers une clé USB** copie les morceaux avec des playlists M3U8 et un fichier rekordbox XML.

### Musique en ligne
Dans la colonne de gauche, **Toutes les sources** relie vos serveurs et vos services. L'étiquette de chaque source dit ce
qu'elle permet.

- **Streaming complet** : votre serveur Navidrome, Jellyfin ou Subsonic, ou un dossier Nextcloud ou NAS. Un morceau se
  charge sur un deck et joue pendant qu'il arrive, avec repères, grille et stems. **Copier sur cet ordinateur** le garde
  pour jouer sans réseau : faites-le avant une soirée.
- **Playlists + match local** : Spotify, Deezer et SoundCloud. Ces services interdisent de mixer leurs morceaux. Vos
  playlists retrouvent donc vos propres fichiers, marqués **Local OK**. **En faire ma playlist** crée la playlist et
  envoie le reste dans la **Liste d'achats**, avec un lien vers Bandcamp, Beatport et Qobuz.
- **Une liste de titres** : un fichier CSV, JSON, M3U8 ou texte venu de n'importe quel service.

Un titre acheté rejoint seul ses playlists dès qu'il est dans la bibliothèque. Pour relier un compte pas à pas :
[Sources musicales](SOURCES.md).

### Corriger une grille
Sur le deck, **Plus d'outils, Corriger la grille rythmique** : décalez, doublez ou divisez le tempo, tapez-le, ou placez
le premier temps. Pour un batteur humain, activez **Grille souple** dans Réglages, Analyse, puis réanalysez.

## Mixer

### Les decks
- **CUE** se tient : le morceau joue depuis le repère tant que vous appuyez.
- **Sync** cale tout d'un clic : tempo, temps et mesure. Le point sous le mot est au centre quand temps et mesures
  tombent ensemble. Si vous poussez le disque avec − ou +, ou sautez d'un temps, le décalage reste et le point s'écarte :
  un clic recale. Un clic sur un deck déjà calé le libère.
  Clic droit : tempo seul, ou accorder aussi la tonalité. `Ctrl E` cale tous les decks sur celui qui mène.
- **Accord** transpose le deck de deux demi-tons au plus pour aller avec l'autre.
- **Quantize**, dans la barre du haut, fait tomber sauts, boucles et samples sur la grille, de 1/16 à 1 temps. Il est coupé
  d'origine : tout part à l'appui. Le bouton clignote quand un son attend son cran. L'aimant d'un deck change ce seul deck.
- **Slip** : la lecture continue en silence pendant un scratch ou une boucle, et reprend là où elle en serait.
- **Verrouiller la tonalité** garde la hauteur quand le tempo change. Transposez de 12 demi-tons au plus.
- Le bouton **…** ouvre la grille, la lecture à l'envers, les séquences de repères et le vinyle timecode.
- Faites tourner le plateau pour scratcher. Glissez la forme d'onde pour vous déplacer.
- En haut, les morceaux défilent sur une même ligne de lecture : graves en rouge, médiums en vert, aigus en bleu. La molette, ou
  les touches `-` et `=`, montre de 2 à 32 mesures. Le compteur `3.17.2` se lit phrase, mesure, temps.
- Au bas du bandeau, la barre rose montre où l'on chante. C'est une estimation tant que les stems ne sont pas séparés.
- Grille mal posée : le bouton en forme de grille ouvre les corrections. **Tap** fixe le tempo : tapez au moins quatre fois en
  rythme, la grille suit une seconde après.

### Les pads
Huit pads par deck. Leur mode se choisit au-dessus : **Repères**, **Boucles**, **Roll**, **Stems**, et dans **Plus** les
boucles gardées, le slicer, les sauts, la mélodie, le sampler, les effets au pad, les **repères en boucle** (le morceau part du
repère et y tourne, un second appui le relâche) et **Frein et backspin**. Avec Slip, le morceau reprend sa place après l'effet. Seize repères par morceau : **1-8** et **9-16**. En mode
Stems, un pad lance l'acapella, l'instrumental ou la batterie seule ; le même les remet. **A / B** compare l'original et
la somme des stems.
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

Au premier usage, cliquez sur **Aucun modèle IA — Télécharger** : le modèle conseillé pour votre ordinateur s'installe,
son empreinte est vérifiée, puis il est essayé sur votre processeur et votre carte graphique. Sans modèle, rien n'est
séparé. L'étiquette au-dessus des decks dit toujours quel modèle travaille et sur quoi : `SCNet · 4 stems · CPU INT8`.

Ensuite, bouton **Séparer**. Coupez, baissez, égalisez ou envoyez en effet chaque partie. **Acapella** et
**Instrumental** sont à un clic. Le calcul commence autour de la tête de lecture : vous pouvez jouer pendant qu'il
avance, et le résultat est gardé pour la prochaine fois.

- **A Original / B Somme** : compare à l'oreille le morceau d'origine et la somme de ses stems, au même instant.
- **StemSwap** : pour chaque stem, choisissez le deck qui le joue. La voix de l'un passe sur l'instrumental de l'autre.
- **Effet rapide** : écho de voix, écho instrumental, frein instrumental, écho de batterie.

| Modèle | Téléchargement | Pour |
|---|---|---|
| **SCNet-large** | 45 Mo | La meilleure qualité en quatre stems. Conseillé à partir de 8 cœurs |
| **SCNet** | 13 Mo | Quatre stems, environ quatre fois plus rapide. Conseillé sur un ordinateur modeste |
| **Mel-RoFormer** | 464 Mo | La voix la plus propre, avec son instrumental. Carte graphique vivement conseillée |
| **MDX-Net** | 30 Mo (voix) ou 119 Mo | La voix seule, vite, sur processeur |
| **Filtres, sans IA** | aucun | Dépanner. Séparation grossière, jamais choisie à votre place |

Tous sont sous licence MIT. Un moteur de calcul s'ajoute au premier téléchargement : 7 à 72 Mo pour un processeur, 220 Mo
environ pour DirectML sous Windows, jusqu'à 313 Mo pour CUDA. Mel-RoFormer occupe environ 5,5 Go de mémoire sur processeur.

Si l'essai annonce moins d'une fois la vitesse de lecture, préparez vos morceaux avant la soirée : clic droit,
**Préparer les stems**, ou `opendeck-cli stems --crate-name "Samedi"`. Ils sont alors calculés en qualité maximale.

## Effets
Panneau **Effets** : trois emplacements par chaîne, une chaîne par deck, plus master, micro, sampler et stems. La durée se
règle en temps. Enregistrez un réglage en préréglage, ou toute la chaîne.

## Sampler, motifs et Jam
Quatre banques de seize pads. Clic droit pour charger un son, ou glissez un morceau dessus. Trois modes : **coup**,
**tenu** et **boucle**, cette dernière suivant le tempo général. Le panneau **Motifs** est une boîte à rythmes à huit
pistes calée sur le mix.

Le panneau **Jam** est un synthé impossible à jouer faux : ses seize touches suivent la tonalité du morceau qui passe. Huit
sons, accords d'une touche, arpège calé sur le tempo. **Clavier** le joue avec les deux rangées de lettres ; `Échap` rend
les raccourcis.

## Automix et suggestions
Le panneau **Assistant** propose la suite d'après la tonalité, le tempo, l'énergie, le genre et l'humeur. Vous réglez
l'importance de chaque critère. Une petite horloge signale un titre que vous avez déjà joué après celui-ci.

Glissez des morceaux dans la file **Automix**, choisissez la durée, de 4 à 32 mesures, et le style, puis `F10`. **Ordre** range la
file : meilleur enchaînement, tempo, énergie ou hasard. **Mixer** lance la transition maintenant, **Passer** écarte le titre
prévu. La flèche en boucle répète la file, le signe infini laisse l'assistant la compléter. Reprenez la main quand vous voulez.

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

Les **paroles** viennent d'un fichier `.lrc` posé à côté du morceau, ou du fichier audio lui-même. Sinon, un bouton les cherche sur
LRCLIB, une base libre : le titre, l'artiste, l'album et la durée lui sont alors envoyés, et rien ne part sans votre clic ou
votre accord dans le panneau **Paroles**. Cliquez une ligne pour y aller, **Sur l'onde** la montre sur la forme d'onde, et la
flèche double les affiche en grand dans la fenêtre des visuels (`P` pour les cacher).

**Réglages, Lumières** envoie des couleurs calées sur le tempo en Art-Net.

## Contrôleurs et platines
- **Contrôleur** : branchez-le, puis Réglages, **Contrôleurs**. Un modèle connu est prêt tout de suite. Pour tout autre,
  **Configurer** ouvre un assistant qui vous fait bouger chaque commande une fois, même si l'appareil ne parle pas MIDI.
  La carte son qu'il contient se choisit au même endroit. Détails dans le [guide des contrôleurs](CONTROLLERS.md).
- **Vinyle timecode** : branchez les platines sur les entrées de la carte son, affectez-les dans Audio, puis Réglages,
  Vinyle timecode, **Vérifier le signal**. À 33 tours, la vitesse doit afficher 1,00×.

## Le téléphone
**Réglages, Téléphone** affiche un code QR à photographier, sur le même Wi-Fi. Rien à installer.
- **Télécommande** : lecture, Sync, volumes, crossfader, recherche et file Automix, depuis la piste.
- **Envoyer des morceaux** : quelqu'un vous envoie un fichier dans la bibliothèque.

L'adresse est secrète, ne marche que sur votre réseau et se ferme seule. Ne montrez le code qu'à ceux à qui vous confiez
le mix.

## Sauvegarder en ligne
**Réglages, Sauvegarde en ligne**. La **synchronisation** chiffre la bibliothèque avant de l'envoyer vers un
dossier, un serveur WebDAV ou S3. Notez la phrase secrète : sans elle, rien n'est récupérable.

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
| `F1` à `F7`, `²` | Panneaux du bas, grande bibliothèque |
| `Ctrl E` | Caler tous les decks |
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
