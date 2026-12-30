# Plan d'exécution

| Phase | Contenu | Critère de sortie |
|---|---|---|
| 0. Socle | Monorepo, licence, règles, CI | Le dépôt compile et la CI tourne |
| 1. Audio | Lecture, synchro, boucles, slip, time-stretch, mixage, effets, limiteur, enregistrement, cartes son | Tests d'intégration verts, 0 allocation dans le rappel audio |
| 2. Bibliothèque | SQLite, imports/exports, crates intelligentes, analyse, auto-organisation, CLI | BPM à ±0,5, annulation du rangement vérifiée, entrées hostiles rejetées |
| 3. Matériel | Contrôleurs MIDI et HID, apprentissage, scripts, DVS, simulateur | Chaque commande simulée agit sur le moteur |
| 4. Interface | Decks, formes d'onde, mixage, bibliothèque, palettes, thèmes, FR/EN | Parcours principal utilisable, sans bouton factice |
| 5. Performance | FX, sampler, patterns, Flip, Automix, suggestions, enregistrement découpé | Fonctions reliées au moteur et testées |
| 6. Avancé | Stems ONNX, timeline studio, visuels, DMX, Icecast, synchronisation cloud | Rendu réel vérifié avec un vrai modèle |
| 7. Durcissement | Fuzzing, endurance, E2E, audits | Aucun panic sur entrées hostiles, mémoire stable |
| 8. Livraison | Paquets, documentation, rapport de validation, `v0.1.0` | Installeurs produits, limites connues écrites |

Règle : on ne passe à la phase suivante qu'avec une compilation propre et des tests verts.

## Mission du 30 décembre

| Phase | Contenu | Critère de sortie |
|---|---|---|
| A. Clé et minutes | Secrets hors du dépôt, intégration continue allégée, contrôle local | Aucun secret dans l'historique, un script vérifie tout |
| B. Icônes | Fond transparent, toutes tailles | Coins vides vérifiés par un test |
| C. Inpulse 200 MK2 | Profil, chemin direct vers le moteur, guide de calage | Mille messages par seconde, aucun perdu |
| D. Réactivité | Action à l'appui, repères en mémoire, démarrage réel | Latence mesurée et affichée |
| E. Formes d'onde | Trois couleurs, zoom, phrases, voix | Pixels comptés dans une capture |
| F. Stems | Modèles libres, sans remplacement silencieux | Somme des stems égale au mix |
| G. Sources | Serveurs personnels, Spotify, Deezer, SoundCloud | Conditions de chaque service respectées |
| H. 2-Deck Pro | Écran complet, fonctions reliées au moteur | Chaque commande vérifiée sur le moteur |
| I. Livraison | Durcissement, endurance, outils, documentation | Tout est vert, limites écrites |
