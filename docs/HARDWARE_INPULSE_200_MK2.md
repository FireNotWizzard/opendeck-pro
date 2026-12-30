# Hercules DJControl Inpulse 200 MK2

Modèle de 2023 (USB `06F8:B130`), à ne pas confondre avec la DJ Console Mk2 de 2005, qui a [sa propre page](controllers/hercules-dj-console-mk2.md).

Branchez-le en USB : OpenDeck Pro le reconnaît à son nom, sans rien régler. Dans **Réglages > Contrôleurs**, cliquez sur
**Utiliser cette carte son** pour envoyer la salle sur les sorties 1-2 et le casque sur 3-4.

## Ce que fait chaque commande

| Commande | Seule | Avec SHIFT |
| --- | --- | --- |
| PLAY / PAUSE | Lecture, pause | Censure, tant qu'elle est tenue |
| CUE | Point CUE | Retour au début du morceau |
| SYNC | Cale tempo et temps | Fait de ce deck le maître |
| Casque | Pré-écoute | Verrouille la tonalité |
| LOAD | Charge le morceau choisi | Éjecte |
| LOOP | Boucle de 4 temps, puis sortie | Mode vinyle |
| 1/2 et X2 | Divise ou double la boucle | Début et fin de boucle |
| Plateau | Dessus : scratch en mode vinyle. Bord : rattrape le temps | Recherche rapide |
| BROWSER | Tourner : parcourir. Appuyer : ouvrir | Changer de panneau |
| ASSISTANT | Suggestions pour enchaîner | Ajoute à la file d'attente |
| BEATMATCH GUIDE | Montre ou cache les flèches | |

Les boutons HOT CUE, STEMS, PAD FX et SAMPLER changent le rôle des quatre pads. L'écran suit.

| Mode | Pads 1 à 4 | Avec SHIFT |
| --- | --- | --- |
| HOT CUE | Pose ou rejoue un repère | Efface le repère |
| STEMS | Coupe voix, mélodie, basse, batterie | |
| PAD FX | Effets 1 à 4, tant que le pad est tenu | Effets 5 à 8 |
| SAMPLER | Sons 1 à 4 à gauche, 5 à 8 à droite | Sons 9 à 16 |

**MASTER, HEADPHONES et la touche casque MASTER** règlent la carte son du contrôleur. L'application ne les suit pas : le
volume serait réglé deux fois.

## Les voyants

- **▲** : ce deck est trop rapide, ralentissez. **▼** : accélérez. Une flèche s'allume à 0,25 BPM d'écart et s'éteint à 0,12.
  Un tempo double ou moitié compte comme bon.
- **◀** : ce deck est en retard, poussez le plateau. **▶** : il est en avance, retenez-le.
- **PLAY** clignote au tempo du deck maître quand le morceau est en pause, et plus vite dans les 30 puis 15 dernières secondes.
- **Anneau du sélecteur** : bleu quand le deck de gauche mène, rouge quand c'est celui de droite.

## Un fader ou un bouton ne réagit pas comme prévu

1. **Réglages > Contrôleurs > Tester et corriger** : actionnez chaque commande, elle se coche. Si une autre se coche à sa
   place, cliquez sur **Corriger** et montrez la bonne. Pour un voyant, **Chercher** les allume un par un.
2. **Diagnostic > Moniteur MIDI en direct** montre ce que le contrôleur envoie, la position lue et la valeur appliquée.
3. **Reprise des faders** : *Immédiat* suit toujours le fader. *Croisement* attend qu'il passe par la valeur affichée.
   *Relatif* ajoute le mouvement à la valeur affichée.

## D'où viennent les numéros

Hercules ne publie pas les messages du MK2. Le profil vient de la liste officielle de l'Inpulse 200 d'origine, du manuel du
MK2, et des numéros relevés par un possesseur du MK2 pour un autre logiciel, qui concordent. **Le profil n'a pas encore été
essayé par nous sur un vrai appareil.** À vérifier en premier :

- le sens du fader de tempo : vers le bas, plus vite ;
- les couleurs de l'anneau ;
- les flèches, dont les numéros changent selon l'état du bouton BEATMATCH GUIDE : l'application allume les deux jeux.

Le voyant de tempo à 0 % est piloté par le contrôleur lui-même.

| Message | Commande |
| --- | --- |
| Canal 1 : CC 0 | Crossfader, sur 14 bits (CC 32) |
| Canal 1 : CC 1, notes 0, 1, 3 | Sélecteur, appui, GUIDE, ASSISTANT |
| Canaux 2 et 3 : CC 0, 1, 2, 4, 5, 8 | Volume, filtre, LOW, HIGH, GAIN, tempo |
| Canaux 2 et 3 : notes 3, 5, 6, 7, 9, 10, 12, 13 | LOOP, SYNC, CUE, PLAY, 1/2, X2, casque, LOAD |
| Canaux 2 et 3 : note 8, CC 9 et 10 | Plateau touché, bord, dessus |
| Canaux 2 et 3 : notes 15 à 18 | HOT CUE, STEMS, PAD FX, SAMPLER |
| Canaux 5 et 6 | Les mêmes avec SHIFT |
| Canaux 7 et 8 : notes 0, 16, 32, 48 et suivantes | Pads des quatre modes, 8 plus loin avec SHIFT |
