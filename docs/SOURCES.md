# Sources musicales

Ce que chaque service permet, comment le relier, et ce qui n'a pas encore été essayé avec un vrai compte. Conditions
relues chez chaque service le 30 décembre 2026.

| Source | Sur un deck | Compte | Ce que vous avez |
|---|---|---|---|
| Vos fichiers | Oui | Aucun | Tout, même hors ligne |
| Navidrome, Jellyfin, Subsonic | Oui, pendant la réception | Le vôtre | Tout : repères, grille, stems, Automix |
| Nextcloud, NAS (WebDAV) | Oui, pendant la réception | Le vôtre | Tout, sans pochettes dans la liste |
| Spotify | **Non, interdit** | Premium | Titres likés, playlists et recherche, reliés à vos fichiers |
| Deezer | **Non, interdit** | Aucun | Playlists publiques, recherche, extraits de 30 secondes au casque |
| SoundCloud | **Non, interdit** | Le vôtre | Titres likés, playlists et recherche, reliés à vos fichiers |
| Tout autre service | Non | Aucun | Import d'une liste CSV, JSON, M3U8 ou texte |

## Pourquoi pas de lecture depuis Spotify, Deezer ou SoundCloud
OpenDeck Pro n'utilise que les accès officiels, dans leurs conditions. Un accès détourné ferait risquer la fermeture de
votre compte.

- **Spotify** interdit de mixer, de superposer ou d'analyser ses morceaux
  ([règlement, III.7 et III.13](https://developer.spotify.com/policy)). Aucun audio ne lui est demandé.
- **SoundCloud** interdit de modifier les morceaux, d'en séparer les voix et de les mêler à ceux d'autres services, et ne
  donne souvent qu'un extrait
  ([conditions](https://developers.soundcloud.com/docs/api/terms-of-use)). Les logiciels DJ qui le lisent ont signé un
  accord avec SoundCloud. Avec un tel accord, il resterait à écrire la méthode `open` de `sources/soundcloud.rs`.
- **Deezer** ne donne que des extraits de 30 secondes
  ([règles](https://developers.deezer.com/guidelines)) et n'accepte plus de nouvelles applications. Aucune connexion à un
  compte n'est donc possible. Ses utilisateurs annoncent une
  [fermeture de l'accès public en janvier 2027](https://en.deezercommunity.com/features-feedback-44/deezer-api-shutdown-in-january-2027-why-has-there-been-no-formal-announcement-83774) :
  l'application le dira, et l'import d'une liste restera possible.

Dans le code, un service qui interdit le mixage n'a aucun moyen d'atteindre un deck : la méthode `open` du contrat
`MusicSourceProvider` refuse par défaut, et seuls les serveurs personnels la fournissent.

## Relier
Tout part de **Bibliothèque, Toutes les sources**. Les mots de passe et les jetons vont dans le trousseau du système.

### Serveur personnel
Choisissez le type, puis l'adresse, l'utilisateur et le mot de passe. `https` est exigé, sauf sur votre réseau local.

### Dossier en ligne
L'adresse WebDAV de Nextcloud est dans **Fichiers, Paramètres**, en bas à gauche. Ajoutez-y le dossier de musique. Si la
connexion en deux étapes est active, créez un mot de passe d'application.

### Spotify
1. Sur [developer.spotify.com](https://developer.spotify.com/dashboard), **Create app**, cochez **Web API** et collez
   l'adresse de retour `http://127.0.0.1:18457/callback`.
2. Collez le **Client ID** dans OpenDeck Pro. Il n'y a pas de code secret à copier.
3. **Se connecter** : votre navigateur s'ouvre, et le mot de passe reste chez Spotify.

Spotify demande un compte **Premium** au propriétaire de l'application et la limite à cinq personnes
([règles](https://developer.spotify.com/personal/documentation/web-api/references/changes/december-2026)). Chacun crée donc
la sienne, et aucun identifiant n'est livré avec OpenDeck Pro. Les droits demandés sont en lecture seule.

### Deezer
Activez Deezer, puis collez l'adresse de votre profil public, ou celle d'une playlist dans la recherche.

### SoundCloud
Même parcours que Spotify, avec un **Client Secret** en plus. SoundCloud
[examine chaque demande d'application](https://developers.soundcloud.com/docs/api/guide) : la réponse peut prendre
quelques jours, ou être négative.

## Retrouver ses fichiers
Un titre en ligne est relié à un fichier quand le titre et l'artiste concordent, sans tenir compte des accents, de la
ponctuation ni des mentions comme « feat. », et que les durées diffèrent de trois secondes au plus. Un remix n'est jamais
pris pour l'original. **En faire ma playlist** crée une playlist avec vos fichiers et envoie les titres manquants dans la
**Liste d'achats**, avec un lien de recherche vers Bandcamp, Beatport et Qobuz. Un fichier acheté puis ajouté rejoint seul
ses playlists. La synchronisation va toujours du service vers vous : rien n'est écrit chez lui.

## Morceaux lus en ligne
Ils sont gardés dans le cache, 8 Go au départ, réglables dans **Réglages, Bibliothèque**. Le morceau joué il y a le plus
longtemps part en premier, jamais celui d'un deck. Une coupure du réseau reprend là où elle s'est arrêtée. L'analyse et les
stems attendent que le fichier soit entier.

## Ce qui n'a pas été essayé
Chaque source a été éprouvée de bout en bout contre des serveurs locaux écrits pour les tests d'après la documentation
officielle, jamais contre le vrai service. Restent à confirmer :

- la connexion réelle à Spotify et à SoundCloud, et l'acceptation par SoundCloud d'une adresse de retour en `http` ;
- les réponses réelles de Deezer, de Navidrome, de Jellyfin, de Nextcloud et d'un NAS ;
- la clause III.5 de Spotify, qui interdit d'associer ses données à celles d'un autre service : l'application les garde
  dans une vue séparée et les compare seulement à vos fichiers. À faire confirmer par Spotify avant un usage commercial.
