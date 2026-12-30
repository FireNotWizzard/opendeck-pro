# Architecture

```
apps/desktop            React + TypeScript (Vite), rendu WebGL2 des formes d'onde
  └─ src-tauri          Coque Tauri v2 : fenêtres, permissions minimales, pont IPC
crates/
  stretch               Signalsmith Stretch (C++ vendorisé) derrière une interface sûre
  audio-engine          Moteur temps réel : decks, mixage, effets, sampler, DVS, enregistrement, cartes son
  analyzer              BPM, grille, tonalité, énergie, phrases, formes d'onde, empreintes
  stems                 Séparation de sources : ONNX Runtime, essai des accélérateurs, cache disque
  hardware              Contrôleurs MIDI et HID : modèles connus, apprentissage, import Mixxx, scripts isolés, simulateur
  library               SQLite, imports/exports, crates intelligentes, rangement réversible
  app-core              Orchestration et protocole de commandes unique, utilisé par Tauri, la CLI et les tests
  cli                   `opendeck-cli` : traitements par lots et serveur local de développement
```

## Flux temps réel
```
Interface / contrôleur ──commandes──► file sans verrou ──► Engine::process (thread audio) ──► carte son
        ▲                                                        │
        └────────────── instantané d'atomiques (60 Hz) ◄─────────┤
        thread de nettoyage ◄── morceaux déchargés, listes ◄─────┘  (rien n'est libéré côté audio)
```
- Les morceaux sont décodés par blocs de 8 192 trames publiés un à un : la lecture démarre avant la fin du décodage.
- Le time-stretch tourne en parallèle de la voie directe avec compensation de latence, pour que le keylock reste
  calé sur le temps. Les repositionnements (≈ 0,9 ms) sont limités à un par rappel.
- Boucle, slip, Flip, slicer et censor travaillent sur la position source, donc à l'échantillon près.
- Chaîne de sortie : decks → effets → faders → crossfader → micro/talkover → effets master → limiteur → prises
  (enregistrement, diffusion) → routage Master / Booth / Casque / sorties directes.

## Changement de carte son
Le moteur est déplacé dans le rappel audio puis rendu à la fermeture du flux. Une carte débranchée fait basculer sur
une sortie virtuelle : la lecture continue, et la carte est rouverte dès son retour.

## Sources musicales
Toutes les sources suivent un même contrat, `MusicSourceProvider` (`app-core/src/sources`) : parcourir, donner une pochette
et, pour les serveurs personnels seulement, ouvrir un fichier à partir d'un octet. La méthode `open` refuse par défaut :
un service qui interdit le mixage n'a aucun chemin vers un deck.

```
serveur ──► réception (reprise après coupure) ──► cache/flux/<empreinte>.part ──► décodeur ──► deck
                                                        └── fichier entier ──► analyse, stems, export USB
```
- Le décodeur lit le fichier qui s'allonge et attend quand il rattrape la réception. Le moteur n'en sait rien.
- Un morceau de serveur a sa fiche en base comme un fichier local : repères, playlists et historique le suivent. Effacé du
  cache, il est redemandé au prochain chargement.
- `library::matching` rapproche les titres d'un service et les fichiers locaux ; `library::wanted` garde les manquants et
  les range dans leurs playlists quand le fichier arrive.

## Paroles et dossiers
- `app-core/src/lyrics.rs` cherche un `.lrc` voisin, puis les étiquettes du fichier, puis le cache, et LRCLIB seulement si
  l'utilisateur le demande. L'interface suit la position du moteur, sans minuterie à elle.
- `app-core/src/browse.rs` liste un dossier de l'ordinateur sans rien ajouter à la bibliothèque : chemins absolus
  seulement, éléments cachés ignorés, 5 000 entrées au plus.

## Une seule porte d'entrée
`opendeck_core::App` reçoit des requêtes typées (`Request`, `BlobRequest`) et publie des événements. L'application de
bureau, `opendeck-cli serve`, les commandes par lots et les tests l'utilisent de la même façon : ce qui est testé dans un
navigateur est donc le même code que dans la fenêtre.

```
React ──► lib/engine.ts ──┬── Tauri : invoke("call"), un canal pour les événements
                          └── navigateur : POST /api/call, WebSocket /api/events
                                     │
                                     ▼
                            opendeck_core::App
```

## Permissions de la fenêtre
La WebView n'a que neuf commandes, pas d'accès aux fichiers, au réseau ni au shell. Les fichiers sont lus par Rust à partir
de chemins choisis dans la boîte de dialogue du système. La fenêtre des visuels ne peut que lire.

## Fabrication
| Fichier | Rôle |
|---|---|
| `scripts/build-release.*` | Compile la CLI, rassemble les licences, lance Tauri, calcule les SHA-256 |
| `src-tauri/tauri.release.conf.json` | Ajoute la CLI et les licences aux paquets |
| `.github/workflows/ci.yml` | Style, tests, parcours, audits à chaque envoi ; Windows et macOS avant une publication |
| `.github/workflows/release.yml` | Paquets des quatre plateformes sur une étiquette `v*` |

## Choix qui surprennent
- **ASIO sans le kit de Steinberg** : sa licence libre est la GPLv3, le projet est en MIT. `audio-engine/src/asio` décrit
  lui-même l'interface des pilotes et leur parle depuis un thread dédié. Hors de Windows, les tests l'exécutent contre un
  pilote d'essai.
- **JACK sous Linux est chargé au lancement**, pas lié : l'application démarre sans lui.
- **ONNX Runtime se télécharge à la demande** : 8 Mo épargnés à ceux qui n'utilisent pas les modèles neuronaux.
- **Un modèle absent ne se remplace pas** : la séparation s'arrête et le dit. Les filtres DSP restent un choix explicite.
- **Un accélérateur se mérite** : à l'installation, chaque modèle est essayé partout où il peut tourner. Un accélérateur
  n'est retenu que si son résultat concorde avec celui du processeur, à 20 dB près.
- **Pas de HTDemucs** : son auteur réserve ses poids à la recherche, malgré le code en MIT. Seuls des modèles aux poids
  libres figurent au catalogue.
- **Panique d'un décodeur isolée** plutôt que redoutée : un fichier piégé donne une erreur, pas une soirée coupée.
- **Jogs en deux modes** quand le contrôleur ne sent pas le doigt : il faut choisir entre calage et scratch.
