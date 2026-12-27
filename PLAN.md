# Plan d'exécution

| Phase | Contenu | Critère de sortie |
|---|---|---|
| 0. Socle | Monorepo, licence, règles, CI | Le dépôt compile et la CI tourne |
| 1. Audio | Lecture, synchro, boucles, slip, time-stretch, mixage, effets, limiteur, enregistrement, cartes son | Tests d'intégration verts, 0 allocation dans le rappel audio |
| 2. Bibliothèque | SQLite, imports/exports, crates intelligentes, analyse, auto-organisation, CLI | BPM à ±0,5, annulation du rangement vérifiée, entrées hostiles rejetées |
| 3. Matériel | Hercules Mk2 HID et MIDI, MIDI Learn, scripts, DVS, simulateur | Chaque commande du Mk2 simulée agit sur le moteur |
| 4. Interface | Decks, formes d'onde, mixage, bibliothèque, palettes, thèmes, FR/EN | Parcours principal utilisable, sans bouton factice |
| 5. Performance | FX, sampler, patterns, Flip, Automix, suggestions, enregistrement découpé | Fonctions reliées au moteur et testées |
| 6. Avancé | Stems ONNX, timeline studio, visuels, DMX, Icecast, synchronisation cloud | Rendu réel vérifié avec un vrai modèle |
| 7. Durcissement | Fuzzing, endurance, E2E, audits | Aucun panic sur entrées hostiles, mémoire stable |
| 8. Livraison | Paquets, documentation, rapport de validation, `v0.1.0` | Installeurs produits, limites connues écrites |

Règle : on ne passe à la phase suivante qu'avec une compilation propre et des tests verts.
