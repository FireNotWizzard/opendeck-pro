# Sécurité

OpenDeck Pro ne parle à personne tant que vous ne le demandez pas, et traite tout fichier importé comme suspect.

## Signaler une faille
Ouvrez un avis privé dans l'onglet **Security** du dépôt GitHub, bouton *Report a vulnerability*. N'ouvrez pas de
ticket public. Joignez la version, le système et, si possible, un fichier qui reproduit le problème.

## Ce que l'on protège, et de quoi

| Menace | Protection | Preuve |
|---|---|---|
| Fichier audio ou tag piégé | Décodeurs en Rust, format reconnu au contenu et non à l'extension, tailles bornées, panique d'un décodeur tiers isolée | `crates/library/tests/fuzz.rs`, `crates/audio-engine/src/decode.rs` |
| Titre ou pochette contenant du HTML ou du SVG | Rien n'est interprété : texte affiché tel quel, SVG refusé, CSP sans script externe ni en ligne | `crates/library/tests`, `apps/desktop/e2e/library.spec.ts` |
| Chemin malveillant (`../`, lien symbolique, nom réservé Windows) | Tout chemin d'écriture passe par `opendeck_library::paths` | `crates/library/src/paths.rs`, `crates/audio-engine/src/recorder.rs` |
| Injection SQL | Requêtes préparées seulement, champs des playlists intelligentes pris dans une liste fermée | `crates/library/tests` |
| Injection de commande | FFmpeg est lancé sans shell, avec une liste d'arguments, un délai maximal, une mémoire bornée et `file` et `pipe` comme seuls protocoles | `crates/audio-engine/src/decode.rs` |
| Interface compromise | Neuf commandes exposées, pas d'accès direct au disque ni au shell, prototypes figés, fenêtre des visuels en lecture seule | `apps/desktop/src-tauri/capabilities`, `src/main.rs` |
| Script de contrôleur hostile | Rhai sans fichier, réseau ni horloge, nombre d'opérations borné | `crates/hardware/tests` |
| Site web qui vise le serveur de développement | Écoute sur `127.0.0.1`, en-têtes `Host` et `Origin` vérifiés | `apps/desktop/e2e/hardware.spec.ts` |
| Appareil du réseau local | Portail fermé par défaut, adresse à 144 bits aléatoires, expiration, taille plafonnée, contenu vérifié | `crates/app-core/tests/network.rs` |
| Modèle ou moteur IA altéré | Téléchargement en HTTPS, SHA-256 inscrit dans le code et vérifié avant usage | `crates/stems/tests` |
| Fausse mise à jour | Paquet signé (Ed25519) avec une clé absente du dépôt, vérifié avant installation, version signée elle aussi : impossible de faire passer une ancienne version pour une nouvelle | `src-tauri/src/update.rs`, `scripts/manifest.mjs` |
| Connexion à un compte détournée | OAuth avec PKCE dans votre navigateur, retour sur `127.0.0.1` protégé par une valeur aléatoire, jeton jamais montré à l'interface ni écrit dans un journal ou une adresse | `crates/app-core/tests/sources.rs` |
| Réponse piégée d'un serveur de musique | Tailles bornées, chemins et textes nettoyés, contenu reconnu avant lecture, pochettes et extraits limités aux domaines du service, liens ouverts seulement vers une liste fermée | `crates/app-core/tests/sources.rs` |
| Fournisseur cloud curieux | Chiffrement avant l'envoi : Argon2id, puis ChaCha20-Poly1305 par blocs | `crates/app-core/tests/network.rs` |
| Dépendance vulnérable | Versions verrouillées, `cargo audit`, `cargo deny`, `pnpm audit` à chaque envoi | `.github/workflows/ci.yml` |

## Connexions sortantes
Aucune sans votre accord. La recherche de mise à jour est la seule qui se répète : l'application la propose une fois, et
elle se coupe dans *Réglages, À propos*. Les autres suivent un geste de votre part :

| Geste | Destination |
|---|---|
| Accepter la recherche de mise à jour, puis à chaque démarrage | GitHub, qui voit une adresse IP comme pour toute page web. Ni identifiant, ni statistique |
| Installer une mise à jour | GitHub |
| Installer un modèle ou ONNX Runtime | GitHub, Hugging Face ou NuGet, ou le miroir de votre choix |
| Chercher des paroles | LRCLIB, qui reçoit titre, artiste, album et durée. À chaque clic, ou d'office si vous l'autorisez dans le panneau **Paroles** |
| Diffuser en direct | Votre serveur Icecast ou Shoutcast |
| Synchroniser | Votre serveur WebDAV ou S3 |
| Ouvrir ou relier une source musicale | Votre serveur, ou Spotify, Deezer ou SoundCloud. Rien tant que la source n'est pas reliée |
| Cliquer sur une boutique ou sur un lien | Votre navigateur s'ouvre sur la page choisie |
| Ouvrir le portail Wi-Fi | Écoute sur votre réseau local seulement |
| Activer les lumières | Votre boîtier Art-Net sur le réseau local |

Le **portail Wi-Fi est en HTTP**, sans chiffrement : sur un réseau public, quelqu'un pourrait voir les fichiers
transiter. Servez-vous-en chez vous ou sur votre propre point d'accès.

## Secrets
Les mots de passe Icecast, WebDAV et de votre serveur, les jetons Spotify et SoundCloud, les clés S3 et la phrase de
chiffrement sont dans le trousseau du système :
Secret Service sous Linux, Trousseau sous macOS, Gestionnaire d'informations d'identification sous Windows. Ils ne sont
jamais écrits en base ni dans les journaux. Sans trousseau, ils restent en mémoire et l'application le dit.

**Phrase de chiffrement perdue : sauvegardes en ligne irrécupérables.** Personne ne peut la retrouver.

## Journaux et diagnostic
Journaux JSON gardés sept jours, sans chemin, titre ni secret. Le diagnostic exporté contient les versions, la
configuration audio, le modèle du contrôleur et des mesures (latence, calcul, coupures, mémoire, messages MIDI), rien d'autre. Relisez-le avant de l'envoyer : c'est du JSON lisible.

## Limites connues
- Les paquets ne sont **pas signés** par un certificat payant : Windows et macOS affichent un avertissement. Vérifiez la
  somme SHA-256 publiée avec chaque version.
- Les mises à jour, elles, sont signées. Mais la toute première installation ne peut se vérifier que par cette somme.
- L'analyse des dépendances signale des paquets « non maintenus » apportés par Tauri et `keyring`, sans faille connue.
- Aucun audit externe n'a été fait.

## Vérifier soi-même
```bash
just audit              # cargo audit, pnpm audit, gitleaks
cargo deny check        # licences et provenances
just fuzz 600           # dix minutes de fichiers et de commandes déformés
```
